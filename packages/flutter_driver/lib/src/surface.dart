import 'dart:async';
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/scheduler.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

import 'errors.dart';
import 'keys.dart';
import 'protocol.dart' as p;

/// How the surface waits. The live driver waits on the clock; tests pass
/// `tester.pump`, so frames are drawn while they wait.
typedef Wait = Future<void> Function(Duration);

/// One semantics node as last read, with the view it is on.
final class Seen {
  const Seen(this.node, this.view, this.element, this.data);
  final SemanticsNode node;
  final RenderView view;
  final p.Element element;
  final SemanticsData data;
}

/// The app as the driver sees and touches it: its semantics tree, and
/// pointer, text and key input. Coordinates on the wire are the screen's
/// pixels; Flutter's are logical pixels, so points are divided by the
/// view's pixel ratio on the way in.
final class Surface {
  Surface({required Wait wait, Duration Function()? clock, bool Function()? drawn, bool byPlace = kReleaseMode})
    : _wait = wait, // ignore: prefer_initializing_formals (a private field, a public name)
      _clock = clock ?? _stopwatch(),
      _drawn = drawn ?? (() => WidgetsBinding.instance.firstFrameRasterized),
      _byPlace = byPlace; // ignore: prefer_initializing_formals (a private field, a public name)

  final Wait _wait;

  /// Whether the first frame has reached the screen. Tests, which draw no
  /// real frames, say so themselves.
  final bool Function() _drawn;

  /// Whether what draws an element is found by its place on the screen: Flutter tells it only
  /// where the app isn't a release build.
  final bool _byPlace;

  /// Time since the driver started.
  final Duration Function() _clock;

  static Duration Function() _stopwatch() {
    final s = Stopwatch()..start();
    return () => s.elapsed;
  }

  int _pointer = 0;

  /// How long the screen must stay still to count as settled.
  static const still = Duration(milliseconds: 100);

  /// A long press, unless the flow says how long.
  static const longPressDefault = Duration(milliseconds: 800);

  /// The longest an action waits for the frame it caused.
  static const frameLimit = Duration(seconds: 1);

  /// How long an action waits for what covers its element to go, as the web's driver does.
  static const uncovered = Duration(seconds: 5);

  // The tree ----------------------------------------------------------------

  /// Every view's semantics tree, in tree order.
  List<Seen> read() {
    final out = <Seen>[];
    for (final view in RendererBinding.instance.renderViews) {
      final root = view.owner?.semanticsOwner?.rootSemanticsNode;
      if (root == null) continue;
      final screen = Offset.zero & view.flutterView.physicalSize;
      _walk(root, Matrix4.identity(), null, null, view, screen, out);
    }
    return out;
  }

  p.Tree tree() => p.Tree([for (final s in read()) s.element], settled: quiet);

  /// Adds [node] and what is under it to [out].
  ///
  /// A node that holds nothing of its own (no words, no actions, no role)
  /// around a single child is left out, and an identifier it carries is
  /// given to the child: `Semantics(identifier: 'signIn', child: button)`
  /// is the button, with that id, as its author meant.
  void _walk(
    SemanticsNode node,
    Matrix4 above,
    int? parent,
    String? carried,
    RenderView view,
    ui.Rect screen,
    List<Seen> out,
  ) {
    final transform = node.transform == null ? above : (above.clone()..multiply(node.transform!));
    final rect = MatrixUtils.transformRect(transform, node.rect);
    final data = node.getSemanticsData();
    final children = <SemanticsNode>[];
    if (!node.mergeAllDescendantsIntoThisNode) {
      node.visitChildren((child) {
        children.add(child);
        return true;
      });
    }
    final own = data.identifier.isEmpty ? null : data.identifier;
    final id = own ?? carried;
    final element = describe(node.id, parent, data, rect, screen, id: id);
    if (children.length == 1 && element.role == 'group' && element.actions.isEmpty) {
      final childId = children.single.getSemanticsData().identifier;
      if (id == null || childId.isEmpty) {
        _walk(children.single, transform, parent, id, view, screen, out);
        return;
      }
    }
    out.add(Seen(node, view, element, data));
    for (final child in children) {
      _walk(child, transform, node.id, null, view, screen, out);
    }
  }

  /// One node as an element. [rect] is in the screen's pixels; [id] is the
  /// identifier it carries, its own or one given to it.
  static p.Element describe(int node, int? parent, SemanticsData data, ui.Rect rect, ui.Rect screen, {String? id}) {
    final f = data.flagsCollection;
    String? text(String s) => s.isEmpty ? null : s;
    final scrolls = _scrollActions.any(data.hasAction);
    final checked = f.isChecked != ui.CheckedState.none
        ? f.isChecked == ui.CheckedState.isTrue
        : f.isToggled != ui.Tristate.none
        ? f.isToggled == ui.Tristate.isTrue
        : null;
    bool? tri(ui.Tristate t) => t == ui.Tristate.none ? null : t == ui.Tristate.isTrue;
    final actions = <String>[
      if (data.hasAction(SemanticsAction.tap) || f.isTextField) 'tap',
      if (data.hasAction(SemanticsAction.longPress)) 'longPress',
      if (f.isTextField && !f.isReadOnly) 'setText',
      if (scrolls) 'scroll',
    ];
    // A control named only by its tooltip (an icon button, an app bar's back button): Flutter
    // gives the tooltip to semantics apart from the label, and a person reads it as its name.
    final label = text(data.label) ?? text(data.tooltip);
    return p.Element(
      node: node,
      parent: parent,
      id: id ?? text(data.identifier),
      role: _role(data, scrolls, label != null),
      label: label,
      value: text(data.value),
      hint: text(data.hint),
      states: p.States(
        enabled: tri(f.isEnabled),
        checked: checked,
        focused: tri(f.isFocused),
        selected: tri(f.isSelected),
        obscured: f.isObscured ? true : null,
      ),
      rect: p.Rect(rect.left, rect.top, rect.width, rect.height),
      hidden: f.isHidden || rect.isEmpty || !rect.overlaps(screen),
      actions: actions,
    );
  }

  static const _scrollActions = [
    SemanticsAction.scrollUp,
    SemanticsAction.scrollDown,
    SemanticsAction.scrollLeft,
    SemanticsAction.scrollRight,
  ];

  /// The element's role, from its flags: one word from a fixed list that
  /// every driver uses.
  static String? _role(SemanticsData data, bool scrolls, bool labelled) {
    final f = data.flagsCollection;
    // A native view inside the app (a web view, a map): what is in it, the
    // device's outside driver reads, and the runner joins to this tree.
    if (data.platformViewId != null) return 'platformView';
    if (f.isTextField) return 'textField';
    if (f.isSlider) return 'slider';
    if (f.isChecked != ui.CheckedState.none) return f.isInMutuallyExclusiveGroup ? 'radio' : 'checkbox';
    if (f.isToggled != ui.Tristate.none) return 'switch';
    if (f.isButton) return 'button';
    if (f.isLink) return 'link';
    if (f.isImage) return 'image';
    if (f.isHeader) return 'header';
    if (scrolls || f.hasImplicitScrolling) return 'list';
    if (data.hasAction(SemanticsAction.tap)) return 'button';
    return labelled ? 'text' : 'group';
  }

  Seen _find(int node) {
    for (final s in read()) {
      if (s.node.id == node) return s;
    }
    throw DriverException(p.ErrorCodes.staleRef, 'node $node is no longer on screen');
  }

  // Settling ----------------------------------------------------------------

  /// Whether the screen is still right now: the first frame is drawn, the app
  /// is in front, and no frame or animation is due.
  bool get quiet {
    final b = WidgetsBinding.instance;
    final state = b.lifecycleState;
    final inFront = state == null || state == AppLifecycleState.resumed || state == AppLifecycleState.inactive;
    return _drawn() && inFront && !b.hasScheduledFrame && b.transientCallbackCount == 0;
  }

  /// Waits until the screen has been [quiet] for [still], or [budget] ends.
  Future<bool> settle(Duration budget) async {
    final started = _clock();
    Duration? since;
    while (true) {
      final now = _clock();
      if (quiet) {
        since ??= now;
        if (now - since >= still) return true;
      } else {
        since = null;
      }
      if (now - started >= budget) return false;
      await _wait(const Duration(milliseconds: 16));
    }
  }

  /// After an action: wait for the frame it caused, so what it changed is
  /// told before the action's answer.
  Future<void> _afterAction() async {
    final b = SchedulerBinding.instance;
    final started = _clock();
    while (b.hasScheduledFrame && _clock() - started < frameLimit) {
      await _wait(const Duration(milliseconds: 16));
    }
  }

  // Acting ------------------------------------------------------------------

  Future<void> act(p.Action action) async {
    switch (action) {
      case p.Tap(:final node, :final point, :final twice):
        final at = await _target(node, point);
        await _tap(at);
        if (twice) {
          await _wait(const Duration(milliseconds: 80));
          await _tap(at);
        }
      case p.LongPress(:final node, :final point, :final durationMs):
        final at = await _target(node, point);
        await _press(at, durationMs == null ? longPressDefault : Duration(milliseconds: durationMs));
      case p.SetText(:final node, :final text):
        await _setText(node, text);
      case p.TypeText(:final text):
        _edit((v) {
          final sel = _selection(v);
          final out = v.text.replaceRange(sel.start, sel.end, text);
          return TextEditingValue(
            text: out,
            selection: TextSelection.collapsed(offset: sel.start + text.length),
          );
        }, 'type into');
      case p.Erase(:final count):
        _edit((v) {
          final sel = _selection(v);
          if (!sel.isCollapsed) {
            return TextEditingValue(
              text: v.text.replaceRange(sel.start, sel.end, ''),
              selection: TextSelection.collapsed(offset: sel.start),
            );
          }
          final before = v.text.substring(0, sel.start).characters;
          final kept = before.take(math.max(0, before.length - count)).toString();
          return TextEditingValue(
            text: kept + v.text.substring(sel.start),
            selection: TextSelection.collapsed(offset: kept.length),
          );
        }, 'erase from');
      case p.Scroll(:final node, :final direction):
        await _scroll(node, direction);
      case p.Swipe(:final node, :final from, :final to, :final durationMs):
        final view = _firstView();
        final by = _logical(view, to).offset - _logical(view, from).offset;
        // From an element: from where it can be touched now, as far as was asked.
        final start = node == null ? _logical(view, from) : await _target(node, null);
        await _drag(start, _Spot(start.offset + by, start.viewId), Duration(milliseconds: durationMs));
      case p.Key(:final key):
        await _key(Chord.parse(key));
      case p.HideKeyboard():
        final focused = _focused();
        // Set aside, it would come back with the window: taken up first, it is let go of for good.
        if (focused != FocusManager.instance.primaryFocus) focused?.requestFocus();
        focused?.unfocus();
        await SystemChannels.textInput.invokeMethod<void>('TextInput.hide');
      case p.SetClipboard(:final text):
        await Clipboard.setData(ClipboardData(text: text));
      case p.Paste():
        final text = (await Clipboard.getData(Clipboard.kTextPlain))?.text;
        if (text == null || text.isEmpty) {
          throw const DriverException(p.ErrorCodes.noMatch, 'the clipboard holds no text to paste');
        }
        _edit((v) {
          final sel = _selection(v);
          return TextEditingValue(
            text: v.text.replaceRange(sel.start, sel.end, text),
            selection: TextSelection.collapsed(offset: sel.start + text.length),
          );
        }, 'paste into');
        // In the step's log: what came off the clipboard, by its length (never its words, which may be secret).
        debugPrint('rehearse: pasted ${text.characters.length} characters from the clipboard');
    }
    await _afterAction();
  }

  RenderView _firstView() {
    final views = RendererBinding.instance.renderViews;
    if (views.isEmpty) throw const DriverException(p.ErrorCodes.internal, 'the app has no view yet');
    return views.first;
  }

  _Spot _logical(RenderView view, p.Point point) {
    final ratio = view.flutterView.devicePixelRatio;
    return _Spot(Offset(point.x / ratio, point.y / ratio), view.flutterView.viewId);
  }

  /// Where to touch: a point, or the centre of what shows of a node, scrolled into view first.
  ///
  /// Where something else would take the touch at that centre (a bar floating over a list, a snack
  /// bar), the node is moved to the middle of the list it is in; if it is covered there too, another
  /// point of it is touched. With none free, the touch waits for the cover to go, then fails naming
  /// it, rather than land on it.
  Future<_Spot> _target(int? node, p.Point? point) async {
    if (node == null) {
      if (point == null) throw const FormatException('an action needs a node or a point');
      return _logical(_firstView(), point);
    }
    final started = _clock();
    for (var look = 0; ; look++) {
      final seen = await _bringIntoView(node);
      final r = seen.element.rect;
      final screen = Offset.zero & seen.view.flutterView.physicalSize;
      final shown = ui.Rect.fromLTWH(r.x, r.y, r.width, r.height).intersect(screen);
      if (seen.element.hidden || shown.isEmpty) {
        throw DriverException(p.ErrorCodes.noMatch, 'node $node is off screen and could not be scrolled into view');
      }
      final ratio = seen.view.flutterView.devicePixelRatio;
      _Spot spot(Offset at) => _Spot(at / ratio, seen.view.flutterView.viewId);
      final drawn = _drawnBy(seen);
      final centre = spot(shown.center);
      final cover = _coverAt(seen, drawn, centre);
      if (cover == null) return centre;
      if (look == 0 && await _centreInList(drawn)) continue;
      final free = _freePoint(seen, drawn, shown, spot);
      final late = _clock() - started >= uncovered;
      if (free == null && !late) {
        await _wait(const Duration(milliseconds: 100));
        continue;
      }
      final name = _named(_nameable(cover, seen, shown.center));
      if (free == null) {
        throw DriverException(
          p.ErrorCodes.noMatch,
          'it is covered by $name, which would take the touch: nothing was touched. '
          'Close or wait for what covers it, or scroll it clear',
        );
      }
      // In the step's log: a touch that is not at the centre needs its reason.
      debugPrint('rehearse: node $node is covered by $name at its centre, so it is touched beside that');
      return free;
    }
  }

  /// Scrolls a node that is built but out of view into view: by its own
  /// `showOnScreen` where it has one, else by scrolling the list it is in
  /// towards it, a page at a time.
  Future<Seen> _bringIntoView(int node) async {
    var seen = _find(node);
    if (!seen.element.hidden) return seen;
    if (seen.data.hasAction(SemanticsAction.showOnScreen)) {
      seen.view.owner?.semanticsOwner?.performAction(node, SemanticsAction.showOnScreen);
      await settle(const Duration(seconds: 1));
      seen = _find(node);
    }
    for (var page = 0; page < 20 && seen.element.hidden; page++) {
      final byNode = {for (final s in read()) s.node.id: s};
      // One around it: what the element itself scrolls (a row swiped aside) does not bring it in.
      final around = byNode[seen.element.parent];
      final list = around == null ? null : _scrollableAround(around, byNode, down: false);
      if (list == null) break;
      final r = seen.element.rect;
      final s = list.element.rect;
      final direction = r.y >= s.y + s.height
          ? p.Direction.down
          : r.y + r.height <= s.y
          ? p.Direction.up
          : r.x >= s.x + s.width
          ? p.Direction.right
          : r.x + r.width <= s.x
          ? p.Direction.left
          : null;
      if (direction == null || !_scrollOnce(list, direction)) break;
      await settle(const Duration(milliseconds: 500));
      seen = _find(node);
    }
    return seen;
  }

  /// The scrollable [seen] is, or is in; with [down], also one inside it,
  /// nearest first (a node that only names a list holds it).
  Seen? _scrollableAround(Seen seen, Map<int, Seen> byNode, {required bool down}) {
    bool scrolls(Seen s) => _scrollActions.any(s.data.hasAction);
    if (scrolls(seen)) return seen;
    if (down) {
      final inside = byNode.values.where((s) => scrolls(s) && _isInside(s, seen.node.id, byNode));
      if (inside.isNotEmpty) return inside.first;
    }
    var at = seen;
    for (var depth = 0; depth < byNode.length; depth++) {
      final up = at.element.parent;
      final above = up == null ? null : byNode[up];
      if (above == null) return null;
      if (scrolls(above)) return above;
      at = above;
    }
    return null;
  }

  static bool _isInside(Seen s, int outer, Map<int, Seen> byNode) {
    var up = s.element.parent;
    for (var depth = 0; up != null && depth < byNode.length; depth++) {
      if (up == outer) return true;
      up = byNode[up]?.element.parent;
    }
    return false;
  }

  /// One page of scroll; false when the list is already at that end.
  /// `down` shows what is further down, as a person's swipe up does.
  bool _scrollOnce(Seen list, p.Direction direction) {
    final action = switch (direction) {
      p.Direction.down => SemanticsAction.scrollUp,
      p.Direction.up => SemanticsAction.scrollDown,
      p.Direction.right => SemanticsAction.scrollLeft,
      p.Direction.left => SemanticsAction.scrollRight,
    };
    if (!list.data.hasAction(action)) return false;
    list.view.owner?.semanticsOwner?.performAction(list.node.id, action);
    return true;
  }

  Duration get _now => _clock();

  void _send(PointerEvent e) => GestureBinding.instance.handlePointerEvent(e);

  PointerDownEvent _down(int id, _Spot at) => PointerDownEvent(
    timeStamp: _now,
    pointer: id,
    device: id,
    kind: PointerDeviceKind.touch,
    position: at.offset,
    viewId: at.viewId,
  );

  PointerUpEvent _up(int id, _Spot at) => PointerUpEvent(
    timeStamp: _now,
    pointer: id,
    device: id,
    kind: PointerDeviceKind.touch,
    position: at.offset,
    viewId: at.viewId,
  );

  Future<void> _tap(_Spot at) => _press(at, const Duration(milliseconds: 30));

  Future<void> _press(_Spot at, Duration hold) async {
    final id = ++_pointer;
    _send(_down(id, at));
    await _wait(hold);
    _send(_up(id, at));
  }

  Future<void> _drag(_Spot from, _Spot to, Duration over) async {
    final id = ++_pointer;
    const frame = Duration(milliseconds: 16);
    final steps = math.max(2, over.inMicroseconds ~/ frame.inMicroseconds);
    _send(_down(id, from));
    var last = from.offset;
    for (var i = 1; i <= steps; i++) {
      await _wait(frame);
      final at = Offset.lerp(from.offset, to.offset, i / steps)!;
      _send(
        PointerMoveEvent(
          timeStamp: _now,
          pointer: id,
          device: id,
          kind: PointerDeviceKind.touch,
          position: at,
          delta: at - last,
          viewId: from.viewId,
        ),
      );
      last = at;
    }
    _send(_up(id, _Spot(to.offset, from.viewId)));
  }

  // What covers what --------------------------------------------------------

  /// What draws [seen]: the render object its semantics come from, or those that take its place on
  /// the screen, the likeliest first. None for a link inside a text, which has no render object of
  /// its own.
  List<RenderObject> _drawnBy(Seen seen) {
    final screen = Offset.zero & seen.view.flutterView.physicalSize;
    final place = _rect(seen);
    final whole = <RenderObject>[];
    final inPart = <RenderObject>[];
    void visit(RenderObject object, Matrix4 transform, ui.Rect clip) {
      if (_byPlace) {
        final bounds = MatrixUtils.transformRect(transform, object.semanticBounds);
        if (_same(bounds, place)) {
          whole.add(object);
        } else if (_same(bounds.intersect(clip), place.intersect(clip))) {
          // Its semantics may be cut to what its list lets show.
          inPart.add(object);
        }
      } else if (identical(object.debugSemantics, seen.node)) {
        whole.add(object);
        return;
      }
      object.visitChildrenForSemantics((child) {
        // One laid out elsewhere (an overlay's) is not where this one would put it.
        if (!identical(child.parent, object)) {
          final above = Matrix4.identity();
          seen.view.applyPaintTransform(seen.view.child!, above);
          visit(child, above..multiply(child.getTransformTo(null)), screen);
          return;
        }
        final within = object.describeApproximatePaintClip(child);
        final inner = transform.clone();
        object.applyPaintTransform(child, inner);
        visit(child, inner, within == null ? clip : clip.intersect(MatrixUtils.transformRect(transform, within)));
      });
    }

    final child = seen.view.child;
    if (child != null) {
      final transform = Matrix4.identity();
      seen.view.applyPaintTransform(child, transform);
      visit(child, transform, screen);
    }
    return [...whole, ...inPart];
  }

  /// Whether two rectangles, in the screen's pixels, are one but for rounding.
  static bool _same(ui.Rect a, ui.Rect b) =>
      a.width > 0 &&
      a.height > 0 &&
      (a.left - b.left).abs() <= 1 &&
      (a.top - b.top).abs() <= 1 &&
      (a.right - b.right).abs() <= 1 &&
      (a.bottom - b.bottom).abs() <= 1;

  /// The render objects a touch at a point reaches, the innermost first.
  static List<RenderObject> _hit(RenderView view, _Spot at) {
    final result = HitTestResult();
    RendererBinding.instance.hitTestInView(result, at.offset, view.flutterView.viewId);
    return [
      for (final entry in result.path)
        if (entry.target case final RenderObject object) object,
    ];
  }

  static bool _isOrIsIn(RenderObject object, Set<RenderObject> outer) {
    for (RenderObject? at = object; at != null; at = at.parent) {
      if (outer.contains(at)) return true;
    }
    return false;
  }

  /// What takes a touch at a point in place of [seen], as the render objects the touch reaches; null
  /// when [seen] takes it. Null too when that can't be told, or when nothing over it is to blame: a
  /// control that ignores touches, or has nothing at that point, takes none anyway, and is touched
  /// as a person would.
  static List<RenderObject>? _coverAt(Seen seen, List<RenderObject> drawn, _Spot at) {
    if (drawn.isEmpty) return null;
    final ours = drawn.toSet();
    final path = _hit(seen.view, at);
    if (path.isEmpty || path.any((o) => _isOrIsIn(o, ours))) return null;
    final onTop = <RenderObject>{for (RenderObject? o = path.first; o != null; o = o.parent) o};
    if (ours.any(onTop.contains)) return null;
    for (final object in drawn) {
      // From the element up to where its branch parts from that of what was hit: would the touch
      // reach it, with only that branch there?
      RenderBox? branch;
      var scrollsUnder = object is RenderAbstractViewport;
      RenderObject? o = object;
      for (; o != null && !onTop.contains(o); o = o.parent) {
        if (o is RenderBox && o.hasSize) branch = o;
        scrollsUnder |= o is RenderAbstractViewport;
      }
      scrollsUnder |= o is RenderAbstractViewport;
      // Words that take no touch themselves are often drawn under what does, such as a card's: a
      // person taps those words. Not so where the words scroll and what is over them stays.
      if (seen.element.actions.isEmpty && !scrollsUnder) continue;
      if (branch == null) continue;
      final alone = BoxHitTestResult();
      branch.hitTest(alone, position: branch.globalToLocal(at.offset));
      if (alone.path.any((e) => e.target is RenderObject && _isOrIsIn(e.target as RenderObject, ours))) return path;
    }
    return null;
  }

  /// Moves the lists an element is in so that it is in their middle. False when it is in none, or
  /// nothing moved.
  Future<bool> _centreInList(List<RenderObject> drawn) async {
    final context = _contextOf(drawn.first);
    if (context == null) return false;
    final before = [
      for (var s = Scrollable.maybeOf(context); s != null; s = Scrollable.maybeOf(s.context)) (s, s.position.pixels),
    ];
    await Scrollable.ensureVisible(context, alignment: 0.5);
    if (before.every((b) => b.$1.position.pixels == b.$2)) return false;
    await settle(const Duration(seconds: 1));
    return true;
  }

  /// The widget tree's place for a render object.
  static BuildContext? _contextOf(RenderObject object) {
    BuildContext? found;
    void visit(Element e) {
      if (found != null) return;
      if (e is RenderObjectElement && identical(e.renderObject, object)) {
        found = e;
        return;
      }
      e.visitChildren(visit);
    }

    WidgetsBinding.instance.rootElement?.visitChildren(visit);
    return found;
  }

  /// A point of what shows of [seen] that takes the touch itself, the nearest to its centre first:
  /// not on something else it holds, such as a row's own button.
  _Spot? _freePoint(Seen seen, List<RenderObject> drawn, ui.Rect shown, _Spot Function(Offset) spot) {
    final all = read();
    final byNode = {for (final s in all) s.node.id: s};
    final inside = [
      for (final s in all)
        if (s.element.actions.isNotEmpty && _isInside(s, seen.node.id, byNode)) _rect(s),
    ];
    final points = [
      for (final x in _across)
        for (final y in _across) Offset(shown.left + shown.width * x, shown.top + shown.height * y),
    ]..sort((a, b) => (a - shown.center).distance.compareTo((b - shown.center).distance));
    final ours = drawn.toSet();
    for (final at in points) {
      if (inside.any((r) => r.contains(at))) continue;
      if (_hit(seen.view, spot(at)).any((o) => _isOrIsIn(o, ours))) return spot(at);
    }
    return null;
  }

  static const _across = [0.05, 0.2, 0.35, 0.5, 0.65, 0.8, 0.95];

  static ui.Rect _rect(Seen s) =>
      ui.Rect.fromLTWH(s.element.rect.x, s.element.rect.y, s.element.rect.width, s.element.rect.height);

  /// The smallest element with words or an id at a point that draws what was hit there, other than
  /// [covered] and what it is in.
  Seen? _nameable(List<RenderObject> path, Seen covered, Offset at) {
    final hit = path.toSet();
    final all = read();
    final byNode = {for (final s in all) s.node.id: s};
    final there = [
      for (final s in all)
        if (!s.element.hidden &&
            _rect(s).contains(at) &&
            (s.element.label ?? s.element.value ?? s.element.id) != null &&
            s.node.id != covered.node.id &&
            !_isInside(covered, s.node.id, byNode))
          s,
    ];
    double size(Seen s) => s.element.rect.width * s.element.rect.height;
    there.sort((a, b) => size(a).compareTo(size(b)));
    for (final s in there) {
      if (_drawnBy(s).any(hit.contains)) return s;
    }
    return null;
  }

  /// An element in the words of a failure: `button "Photos" (id tabPhotos)`.
  static String _named(Seen? s) {
    if (s == null) return 'something with no name';
    final e = s.element;
    final words = (e.label ?? e.value)?.replaceAll('\n', ' ');
    return [e.role ?? 'something', if (words != null) '"$words"', if (e.id != null) '(id ${e.id})'].join(' ');
  }

  // Text --------------------------------------------------------------------

  Future<void> _setText(int node, String text) async {
    final seen = _find(node);
    if (!seen.data.flagsCollection.isTextField) {
      throw DriverException(
        p.ErrorCodes.unsupported,
        'setText needs a text field; node $node is ${seen.element.role ?? 'not one'}',
      );
    }
    final spot = await _target(node, null);
    await _tap(spot);
    await _afterAction();
    // A window that is not the active one (another app's, on Linux) may keep
    // the focus from the field: the field under the tap is then used as it is.
    final field = _focusedField() ?? _fieldAt(spot.offset);
    if (field != null) {
      field.userUpdateTextEditingValue(
        TextEditingValue(
          text: text,
          selection: TextSelection.collapsed(offset: text.length),
        ),
        SelectionChangedCause.keyboard,
      );
      return;
    }
    // A field drawn by something other than EditableText: ask it through
    // semantics, as a screen reader would.
    final again = _find(node);
    if (!again.data.hasAction(SemanticsAction.setText)) {
      throw DriverException(p.ErrorCodes.unsupported, 'node $node did not take the focus, so its text cannot be set');
    }
    again.view.owner?.semanticsOwner?.performAction(node, SemanticsAction.setText, text);
  }

  /// The text field nearest a point, focused or not: the one a tap there meant.
  EditableTextState? _fieldAt(Offset at) {
    EditableTextState? best;
    var bestDistance = double.infinity;
    void visit(Element e) {
      if (e is StatefulElement && e.state is EditableTextState) {
        final state = e.state as EditableTextState;
        final box = state.renderEditable;
        if (box.attached && box.hasSize) {
          final rect = box.localToGlobal(Offset.zero) & box.size;
          final distance = rect.contains(at) ? 0.0 : (rect.center - at).distance;
          if (distance < bestDistance) {
            best = state;
            bestDistance = distance;
          }
        }
      }
      e.visitChildren(visit);
    }

    WidgetsBinding.instance.rootElement?.visitChildren(visit);
    // Within a field's reach: a tap far from every field meant none of them.
    return bestDistance < 64 ? best : null;
  }

  /// What has the focus; while another app's window is in front, what had it. Flutter then sets the
  /// focus aside, on the root of the app, and gives it back once the app's window is in front again:
  /// on a desktop where several apps run side by side, any of them may be the one in front.
  static FocusNode? _focused() {
    final manager = FocusManager.instance;
    var node = manager.primaryFocus;
    final state = WidgetsBinding.instance.lifecycleState;
    if (node != manager.rootScope || state == null || state == AppLifecycleState.resumed) return node;
    while (node is FocusScopeNode && node.focusedChild != null) {
      node = node.focusedChild;
    }
    return node;
  }

  /// The text field that has the focus, if any.
  EditableTextState? _focusedField() {
    final context = _focused()?.context;
    if (context == null) return null;
    if (context is StatefulElement && context.state is EditableTextState) return context.state as EditableTextState;
    return context.findAncestorStateOfType<EditableTextState>();
  }

  static TextSelection _selection(TextEditingValue v) =>
      v.selection.isValid ? v.selection : TextSelection.collapsed(offset: v.text.length);

  /// Changes the focused field's text as a keyboard would: its formatters
  /// and its `onChanged` run.
  void _edit(TextEditingValue Function(TextEditingValue) change, String what) {
    final field = _focusedField();
    if (field == null) throw DriverException(p.ErrorCodes.noMatch, 'no text field has the focus to $what');
    if (field.widget.readOnly) throw DriverException(p.ErrorCodes.unsupported, 'the focused field is read-only');
    field.userUpdateTextEditingValue(change(field.textEditingValue), SelectionChangedCause.keyboard);
  }

  // Keys --------------------------------------------------------------------

  Future<void> _key(Chord chord) async {
    final field = _focusedField();
    if (chord.isPlainEnter && field != null) {
      // Enter submits a field through its input action, on every platform.
      if (field.widget.maxLines != 1) {
        _edit((v) {
          final sel = _selection(v);
          return TextEditingValue(
            text: v.text.replaceRange(sel.start, sel.end, '\n'),
            selection: TextSelection.collapsed(offset: sel.start + 1),
          );
        }, 'type into');
      } else {
        field.performAction(field.widget.textInputAction ?? TextInputAction.done);
      }
      return;
    }
    for (final m in chord.modifiers) {
      _keyEvent(m, down: true);
    }
    _keyEvent(chord.key, down: true);
    await _wait(const Duration(milliseconds: 20));
    _keyEvent(chord.key, down: false);
    for (final m in chord.modifiers.reversed) {
      _keyEvent(m, down: false);
    }
  }

  /// Sends a key event the way the engine's are delivered: to the keyboard's
  /// state and handlers, then to the focused widget's shortcuts.
  void _keyEvent(KeyPair key, {required bool down}) {
    final KeyEvent event = down
        ? KeyDownEvent(physicalKey: key.physical, logicalKey: key.logical, character: key.character, timeStamp: _now)
        : KeyUpEvent(physicalKey: key.physical, logicalKey: key.logical, timeStamp: _now);
    final keyboard = HardwareKeyboard.instance;
    if (down && keyboard.physicalKeysPressed.contains(key.physical)) return;
    if (!down && !keyboard.physicalKeysPressed.contains(key.physical)) return;
    keyboard.handleKeyEvent(event);
    // Focus and shortcuts still hear keys only through this handler, which the
    // framework itself sets; it is deprecated in favour of one not yet built.
    // ignore: deprecated_member_use
    ServicesBinding.instance.keyEventManager.keyMessageHandler?.call(KeyMessage([event], null));
  }

  // Scrolling ---------------------------------------------------------------

  /// Scrolls the list [node] is, holds or is in; else the largest list on
  /// screen; with none, swipes across the screen. At the end of a list
  /// nothing moves, as nothing would for a person.
  Future<void> _scroll(int? node, p.Direction direction) async {
    final seen = read();
    final byNode = {for (final s in seen) s.node.id: s};
    Seen? target;
    if (node != null) {
      final at = byNode[node] ?? (throw DriverException(p.ErrorCodes.staleRef, 'node $node is no longer on screen'));
      target = _scrollableAround(at, byNode, down: true);
    } else {
      final lists = seen.where((s) => !s.element.hidden && _scrollActions.any(s.data.hasAction));
      double area(Seen s) => s.element.rect.width * s.element.rect.height;
      target = lists.fold<Seen?>(null, (best, s) => best == null || area(s) > area(best) ? s : best);
    }
    if (target != null) {
      _scrollOnce(target, direction);
      return;
    }
    final view = _firstView();
    final size = view.flutterView.physicalSize / view.flutterView.devicePixelRatio;
    final centre = size.center(Offset.zero);
    final reach = Offset(size.width * 0.3, size.height * 0.3);
    final delta = switch (direction) {
      p.Direction.down => Offset(0, -reach.dy),
      p.Direction.up => Offset(0, reach.dy),
      p.Direction.right => Offset(-reach.dx, 0),
      p.Direction.left => Offset(reach.dx, 0),
    };
    final id = view.flutterView.viewId;
    await _drag(_Spot(centre - delta / 2, id), _Spot(centre + delta / 2, id), const Duration(milliseconds: 300));
  }

  // Pictures ----------------------------------------------------------------

  /// What the app drew, as a PNG: in the screen's pixels, or drawn [scale] times finer.
  Future<Uint8List> screenshot([double scale = 1]) async {
    final view = _firstView();
    // The render view's own layer: the root of what the app draws. Reading a
    // render object's layer is meant for the object itself, but it is the
    // one way to the picture that works in a release build.
    // ignore: invalid_use_of_protected_member
    final layer = view.layer;
    if (layer is! OffsetLayer) {
      throw const DriverException(p.ErrorCodes.unsupported, 'nothing has been drawn yet');
    }
    // The layer scales by the pixel ratio itself, so bounds in the screen's
    // pixels at a ratio of 1 give the picture at full size, and a higher one
    // draws the same layers again with more pixels: finer, not enlarged.
    final image = await layer.toImage(Offset.zero & view.flutterView.physicalSize, pixelRatio: scale);
    try {
      final png = await image.toByteData(format: ui.ImageByteFormat.png);
      if (png == null) throw const DriverException(p.ErrorCodes.internal, 'the picture could not be encoded');
      return png.buffer.asUint8List(png.offsetInBytes, png.lengthInBytes);
    } finally {
      image.dispose();
    }
  }
}

final class _Spot {
  const _Spot(this.offset, this.viewId);
  final Offset offset;
  final int viewId;
}
