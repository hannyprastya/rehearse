// The surface against a real widget tree: the semantics it reads, and the
// pointer, text and key input it makes. Waiting pumps frames, so the app
// reacts as it would live.

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:rehearse_driver/src/errors.dart';
import 'package:rehearse_driver/src/protocol.dart' as p;
import 'package:rehearse_driver/src/surface.dart';

/// What the test app heard.
final class Heard {
  final List<String> events = [];
  final TextEditingController pin = TextEditingController();
}

class TestApp extends StatefulWidget {
  const TestApp(this.heard, {super.key, this.busy = false});
  final Heard heard;
  final bool busy;

  @override
  State<TestApp> createState() => _TestAppState();
}

class _TestAppState extends State<TestApp> {
  bool remember = false;
  String shown = 'Nothing yet';
  // A field that never takes the focus, as one in a window that is not the active one.
  final FocusNode unfocusable = FocusNode(canRequestFocus: false);

  @override
  void dispose() {
    unfocusable.dispose();
    super.dispose();
  }

  void hear(String e) => setState(() {
    widget.heard.events.add(e);
    shown = e;
  });

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      home: CallbackShortcuts(
        bindings: {const SingleActivator(LogicalKeyboardKey.keyS, control: true): () => hear('saved')},
        child: Focus(
          autofocus: true,
          child: Scaffold(
            // An icon button named only by its tooltip, as an app bar's back button is.
            appBar: AppBar(
              leading: IconButton(icon: const Icon(Icons.arrow_back), tooltip: 'Back', onPressed: () => hear('back')),
              title: const Text('Home'),
            ),
            body: Column(
              children: [
                Semantics(
                  identifier: 'pin',
                  child: TextField(
                    controller: widget.heard.pin,
                    decoration: const InputDecoration(labelText: 'PIN', hintText: '4 digits'),
                    inputFormatters: [FilteringTextInputFormatter.digitsOnly],
                    onChanged: (v) => widget.heard.events.add('changed $v'),
                    onSubmitted: (v) => hear('submitted $v'),
                  ),
                ),
                Semantics(
                  identifier: 'note',
                  child: TextField(
                    focusNode: unfocusable,
                    decoration: const InputDecoration(labelText: 'Note'),
                    inputFormatters: [FilteringTextInputFormatter.digitsOnly],
                    onChanged: (v) => widget.heard.events.add('note $v'),
                  ),
                ),
                Semantics(
                  identifier: 'signIn',
                  child: FilledButton(onPressed: () => hear('signed in'), child: const Text('Sign in')),
                ),
                CheckboxListTile(
                  title: const Text('Remember me'),
                  value: remember,
                  onChanged: (v) => setState(() => remember = v ?? false),
                ),
                GestureDetector(
                  onDoubleTap: () => hear('waved'),
                  child: Semantics(identifier: 'greeting', child: const Text('Hello')),
                ),
                Text(shown),
                if (widget.busy) const CircularProgressIndicator(),
                Expanded(
                  child: Semantics(
                    identifier: 'items',
                    child: ListView.builder(
                      itemCount: 30,
                      itemExtent: 50,
                      itemBuilder: (context, i) => ListTile(
                        title: Text('Item ${i + 1}'),
                        onTap: () => hear('opened ${i + 1}'),
                        onLongPress: () => hear('held ${i + 1}'),
                      ),
                    ),
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// A list with a bar over its lower end, as many apps have.
class _UnderBar extends StatefulWidget {
  const _UnderBar({required this.hear, required this.rows, required this.listHeight, required this.barAt});
  final void Function(String) hear;
  final int rows;
  final double listHeight;
  final double barAt;

  @override
  State<_UnderBar> createState() => _UnderBarState();
}

class _UnderBarState extends State<_UnderBar> {
  bool bar = true;

  @override
  Widget build(BuildContext context) => Stack(
    children: [
      Positioned(
        left: 0,
        right: 0,
        top: 0,
        height: widget.listHeight,
        child: ListView.builder(
          itemCount: widget.rows,
          itemExtent: 60,
          itemBuilder: (context, i) => Dismissible(
            key: ValueKey(i),
            confirmDismiss: (_) async {
              widget.hear('swept ${i + 1}');
              return false;
            },
            child: ListTile(
              title: Text('Row ${i + 1}'),
              onTap: () => widget.hear('row ${i + 1}'),
              onLongPress: () => widget.hear('held ${i + 1}'),
            ),
          ),
        ),
      ),
      if (bar)
        Positioned(
          left: 0,
          right: 0,
          top: widget.barAt,
          height: 110,
          child: Material(
            child: Row(
              children: [
                Expanded(
                  child: InkWell(
                    onTap: () => widget.hear('photos'),
                    child: const Center(child: Text('Photos')),
                  ),
                ),
              ],
            ),
          ),
        ),
      Positioned(
        right: 0,
        top: 0,
        child: TextButton(
          onPressed: () {
            widget.hear('leaving');
            Future<void>.delayed(const Duration(seconds: 2), () => setState(() => bar = false));
          },
          child: const Text('Leave soon'),
        ),
      ),
    ],
  );
}

void main() {
  late Heard heard;
  late Surface surface;
  late SemanticsHandle semantics;

  Future<void> start(WidgetTester tester, {bool busy = false}) async {
    heard = Heard();
    semantics = tester.ensureSemantics();
    addTearDown(heard.pin.dispose);
    var now = Duration.zero;
    surface = Surface(
      wait: (d) async {
        now += d;
        await tester.pump(d);
      },
      clock: () => now,
      drawn: () => true,
    );
    await tester.pumpWidget(TestApp(heard, busy: busy));
    await tester.pump();
  }

  /// Starts with [build]'s widgets on the screen, told what [build]'s callbacks hear.
  Future<List<String>> startOn(
    WidgetTester tester,
    Widget Function(void Function(String) hear) build, {
    bool byPlace = false,
  }) async {
    final events = <String>[];
    semantics = tester.ensureSemantics();
    var now = Duration.zero;
    surface = Surface(
      wait: (d) async {
        now += d;
        await tester.pump(d);
      },
      clock: () => now,
      drawn: () => true,
      byPlace: byPlace,
    );
    await tester.pumpWidget(MaterialApp(home: Scaffold(body: build(events.add))));
    await tester.pump();
    return events;
  }

  /// A list of rows 60 high behind a bar of 110 that floats [barAt] from the top, on a screen 600 high.
  Future<List<String>> startUnder(
    WidgetTester tester, {
    required bool byPlace,
    int rows = 30,
    double listHeight = 600,
    double barAt = 490,
  }) => startOn(
    tester,
    byPlace: byPlace,
    (hear) => _UnderBar(hear: hear, rows: rows, listHeight: listHeight, barAt: barAt),
  );

  p.Element el(bool Function(p.Element) test) => surface.tree().elements.firstWhere(test);
  p.Element byId(String id) => el((e) => e.id == id);
  p.Element byLabel(String label) => el((e) => e.label == label);

  /// Whether an element with this label is in view. Items far down a list
  /// are not built at all until scrolled near, so are not in the tree.
  bool inView(String label) => surface.tree().elements.any((e) => e.label == label && !e.hidden);

  // The handle is let go inside the test: flutter_test checks for one left
  // over before tearDown runs.
  void check(
    String name,
    Future<void> Function(WidgetTester tester) body, {
    TestVariant<Object?> on = const DefaultTestVariant(),
  }) {
    testWidgets(name, variant: on, (tester) async {
      try {
        await body(tester);
      } finally {
        semantics.dispose();
      }
    });
  }

  check('the tree: ids, roles, words, states, in the screen\'s pixels', (tester) async {
    await start(tester);
    final view = tester.view;
    final ratio = view.devicePixelRatio;

    final pin = byId('pin');
    expect(pin.role, 'textField');
    expect(pin.label, 'PIN');
    expect(pin.states.enabled, isTrue);
    expect(pin.actions, containsAll(['tap', 'setText']));
    final field = tester.getRect(find.byType(TextField).first);
    expect(pin.rect.x, closeTo(field.left * ratio, 1));
    expect(pin.rect.width, closeTo(field.width * ratio, 1));

    // An identifier wrapped around a button is the button's.
    final signIn = byId('signIn');
    expect(signIn.role, 'button');
    expect(signIn.label, 'Sign in');
    expect(signIn.actions, ['tap']);

    final remember = byLabel('Remember me');
    expect(remember.role, 'checkbox');
    expect(remember.states.checked, isFalse);

    expect(byId('items').role, 'list', reason: 'the id reaches the list through the nodes that hold nothing');
    expect(byId('items').actions, contains('scroll'));
    expect(byLabel('Item 1').hidden, isFalse);
    expect(byLabel('Item 10').hidden, isTrue, reason: 'built ahead of the scroll, but not in view');
    expect(inView('Item 30'), isFalse);

    final tree = surface.tree();
    final nodes = {for (final e in tree.elements) e.node};
    expect(nodes.length, tree.elements.length, reason: 'each node once');
    for (final e in tree.elements) {
      if (e.parent != null) expect(nodes, contains(e.parent), reason: 'a parent is in the tree');
    }
    // A parent comes before its children.
    final seen = <int>{};
    for (final e in tree.elements) {
      if (e.parent != null) expect(seen, contains(e.parent));
      seen.add(e.node);
    }
  });

  check('a button named only by its tooltip is found by it', (tester) async {
    await start(tester);
    final back = byLabel('Back');
    expect(back.role, 'button');
    expect(back.actions, contains('tap'));
    await surface.act(p.Tap(node: back.node));
    expect(heard.events, ['back']);
  });

  check('tap: a pointer tap at the centre of the node', (tester) async {
    await start(tester);
    await surface.act(p.Tap(node: byId('signIn').node));
    expect(heard.events, ['signed in']);
    await surface.act(p.Tap(node: byLabel('Remember me').node));
    expect(byLabel('Remember me').states.checked, isTrue);
  });

  check('tap at a point, in the screen\'s pixels', (tester) async {
    await start(tester);
    final c = tester.getCenter(find.text('Sign in')) * tester.view.devicePixelRatio;
    await surface.act(p.Tap(point: p.Point(c.dx, c.dy)));
    expect(heard.events, ['signed in']);
  });

  check('a button under something else is not pressed: the tap lands on what covers it', (tester) async {
    await start(tester);
    final signIn = byId('signIn').node;
    showDialog<void>(
      context: tester.element(find.text('Sign in')),
      builder: (_) => const AlertDialog(content: SizedBox(width: 2000, height: 2000)),
    );
    await tester.pumpAndSettle();
    await surface.act(p.Tap(node: signIn)).catchError((_) {});
    expect(heard.events, isEmpty);
  });

  // Something over an element: found as Flutter tells it, and by its place, as a release build has to.
  for (final byPlace in [false, true]) {
    final how = byPlace ? ' (by its place)' : '';

    check('a row under a floating bar is scrolled clear of it and tapped$how', (tester) async {
      final heard = await startUnder(tester, byPlace: byPlace);
      final row = byLabel('Row 9');
      expect(row.hidden, isFalse, reason: 'semantics show it, though the bar covers it');
      await surface.act(p.Tap(node: row.node));
      expect(heard, ['row 9']);
      await surface.act(p.LongPress(node: byLabel('Row 18').node));
      expect(heard, ['row 9', 'held 18']);
    });

    check('a row half under the bar, with nowhere to scroll, is tapped where it shows$how', (tester) async {
      final heard = await startUnder(tester, byPlace: byPlace, rows: 10, barAt: 560);
      await surface.act(p.Tap(node: byLabel('Row 10').node));
      expect(heard, ['row 10']);
    });

    check('an element covered whole is not touched, and what covers it is named$how', (tester) async {
      final heard = await startUnder(tester, byPlace: byPlace, rows: 10, barAt: 490);
      await expectLater(
        surface.act(p.Tap(node: byLabel('Row 10').node)),
        throwsA(
          isA<DriverException>()
              .having((e) => e.code, 'code', 'no_match')
              .having((e) => e.message, 'message', contains('it is covered by button "Photos"'))
              .having((e) => e.message, 'message', contains('nothing was touched')),
        ),
      );
      expect(heard, isEmpty);
    });

    check('what covers an element is waited for to go$how', (tester) async {
      final heard = await startUnder(tester, byPlace: byPlace, rows: 10, barAt: 490);
      await surface.act(p.Tap(node: byLabel('Leave soon').node));
      expect(heard, ['leaving']);
      await surface.act(p.Tap(node: byLabel('Row 10').node));
      expect(heard, ['leaving', 'row 10']);
    });

    check('a row its list has scrolled half away is tapped where it shows$how', (tester) async {
      final heard = await startUnder(tester, byPlace: byPlace, listHeight: 430, barAt: 430);
      await surface.act(p.Tap(node: byLabel('Row 8').node));
      expect(heard, ['row 8']);
      expect(tester.getRect(find.text('Row 8')).top, greaterThan(420), reason: 'where it was');
    });

    check('a swipe from an element under the bar starts on the element$how', (tester) async {
      final heard = await startUnder(tester, byPlace: byPlace);
      final row = byLabel('Row 9');
      final c = p.Point(row.rect.x + row.rect.width / 2, row.rect.y + row.rect.height / 2);
      await surface.act(p.Swipe(node: row.node, from: c, to: p.Point(0, c.y), durationMs: 200));
      await tester.pumpAndSettle();
      expect(heard, ['swept 9']);
    });

    check('what takes no touch itself is touched as a person would$how', (tester) async {
      final heard = await startOn(
        tester,
        byPlace: byPlace,
        (hear) => Column(
          children: [
            const FilledButton(onPressed: null, child: Text('Disabled')),
            IgnorePointer(
              child: FilledButton(onPressed: () => hear('ignored'), child: const Text('Ignores')),
            ),
            // A card whose words lie under what takes its taps.
            SizedBox(
              width: 200,
              height: 80,
              child: Stack(
                children: [
                  const Center(child: Text('On the card')),
                  Positioned.fill(
                    child: Semantics(
                      container: true,
                      child: GestureDetector(behavior: HitTestBehavior.opaque, onTap: () => hear('card')),
                    ),
                  ),
                ],
              ),
            ),
          ],
        ),
      );
      await surface.act(p.Tap(node: byLabel('Disabled').node));
      await surface.act(p.Tap(node: el((e) => e.label == 'Ignores').node));
      expect(heard, isEmpty);
      await surface.act(p.Tap(node: byLabel('On the card').node));
      expect(heard, ['card']);
    });

    check('beside its centre, a touch keeps off what else the element holds$how', (tester) async {
      final heard = await startOn(
        tester,
        byPlace: byPlace,
        (hear) => Stack(
          // Larger than the row, or it would take the row's place itself.
          fit: StackFit.expand,
          children: [
            Align(
              alignment: Alignment.topLeft,
              child: Semantics(
                container: true,
                explicitChildNodes: true,
                label: 'The row',
                button: true,
                onTap: () => hear('row by semantics'),
                child: GestureDetector(
                  excludeFromSemantics: true,
                  behavior: HitTestBehavior.opaque,
                  onTap: () => hear('row'),
                  child: SizedBox(
                    width: 300,
                    height: 60,
                    child: Row(
                      children: [
                        TextButton(onPressed: () => hear('delete'), child: const Text('Delete')),
                        const Spacer(),
                      ],
                    ),
                  ),
                ),
              ),
            ),
            Positioned(
              left: 100,
              top: 0,
              child: GestureDetector(
                behavior: HitTestBehavior.opaque,
                onTap: () => hear('cover'),
                child: const SizedBox(width: 150, height: 60),
              ),
            ),
          ],
        ),
      );
      await surface.act(p.Tap(node: byLabel('The row').node));
      expect(heard, ['row']);
    });
  }

  check('a tap on an item out of view scrolls it into view first', (tester) async {
    await start(tester);
    final item = byLabel('Item 11');
    expect(item.hidden, isTrue);
    await surface.act(p.Tap(node: item.node));
    expect(heard.events, ['opened 11']);
    expect(inView('Item 11'), isTrue);
  });

  check('doubleTap and longPress', (tester) async {
    await start(tester);
    await surface.act(p.Tap(node: byId('greeting').node, twice: true));
    await tester.pump(const Duration(milliseconds: 400));
    expect(heard.events, ['waved']);
    await surface.act(p.LongPress(node: byLabel('Item 2').node));
    expect(heard.events.last, 'held 2');
  });

  check('setText replaces the text as a keyboard would: formatters and onChanged run', (tester) async {
    await start(tester);
    heard.pin.text = '99';
    await surface.act(p.SetText(node: byId('pin').node, text: '12a34'));
    expect(heard.pin.text, '1234', reason: 'the digits-only formatter ran');
    expect(heard.events, contains('changed 1234'));
    expect(byId('pin').value, '1234');
    expect(byId('pin').states.focused, isTrue);
  });

  check('setText reaches a field that did not take the focus, as a keyboard would', (tester) async {
    await start(tester);
    await surface.act(p.SetText(node: byId('note').node, text: '42x'));
    expect(heard.events, contains('note 42'), reason: 'its formatter and onChanged ran');
    expect(byId('note').value, '42');
  });

  check('type adds at the cursor; erase removes before it; enter submits', (tester) async {
    await start(tester);
    await surface.act(p.SetText(node: byId('pin').node, text: '12'));
    await surface.act(const p.TypeText('39'));
    expect(heard.pin.text, '1239');
    await surface.act(const p.Erase(1));
    await surface.act(const p.TypeText('4'));
    expect(heard.pin.text, '1234');
    await surface.act(const p.Erase(10));
    expect(heard.pin.text, '');
    await surface.act(const p.TypeText('1234'));
    await surface.act(const p.Key('enter'));
    expect(heard.events.last, 'submitted 1234');
  });

  check('with another app\'s window in front, the field that had the focus still takes the text', (tester) async {
    await start(tester);
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.platform,
      (call) async => call.method == 'Clipboard.getData' ? {'text': '34'} : null,
    );
    addTearDown(() => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(SystemChannels.platform, null));
    addTearDown(() => tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed));
    await surface.act(p.SetText(node: byId('pin').node, text: '12'));
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
    await tester.pump();
    expect(FocusManager.instance.primaryFocus, FocusManager.instance.rootScope, reason: 'Flutter set it aside');
    await surface.act(const p.Paste());
    expect(heard.pin.text, '1234');
    await surface.act(const p.Erase(1));
    await surface.act(const p.TypeText('5'));
    expect(heard.pin.text, '1235');

    // Put away, it stays so, in front again too.
    await surface.act(const p.HideKeyboard());
    final gone = throwsA(isA<DriverException>().having((e) => e.code, 'code', 'no_match'));
    await expectLater(surface.act(const p.TypeText('6')), gone);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
    await tester.pump();
    await expectLater(surface.act(const p.TypeText('6')), gone);
    expect(heard.pin.text, '1235');
    // Only on a desktop does Flutter set the focus aside.
  }, on: TargetPlatformVariant.desktop());

  check('type with no field focused says so', (tester) async {
    await start(tester);
    await expectLater(
      surface.act(const p.TypeText('x')),
      throwsA(isA<DriverException>().having((e) => e.code, 'code', 'no_match')),
    );
  });

  check('a shortcut reaches the app\'s shortcuts', (tester) async {
    await start(tester);
    await surface.act(const p.Key('ctrl+s'));
    expect(heard.events, ['saved']);
    expect(HardwareKeyboard.instance.logicalKeysPressed, isEmpty, reason: 'every key let go');
  });

  check('scroll down shows what is further down; up comes back', (tester) async {
    await start(tester);
    final list = byId('items').node;
    for (var i = 0; i < 10 && !inView('Item 22'); i++) {
      await surface.act(p.Scroll(node: list, direction: p.Direction.down));
    }
    expect(inView('Item 22'), isTrue);
    expect(inView('Item 1'), isFalse);
    for (var i = 0; i < 10; i++) {
      await surface.act(p.Scroll(node: list, direction: p.Direction.up));
    }
    expect(inView('Item 1'), isTrue);
  });

  check('scroll without a node scrolls the largest list; from inside one, that list', (tester) async {
    await start(tester);
    await surface.act(const p.Scroll(direction: p.Direction.down));
    expect(inView('Item 1'), isFalse);
    final inside = surface.tree().elements.firstWhere((e) => (e.label ?? '').startsWith('Item') && !e.hidden);
    await surface.act(p.Scroll(node: inside.node, direction: p.Direction.up));
    expect(inView('Item 1'), isTrue);
  });

  check('swipe: a drag between two points', (tester) async {
    await start(tester);
    final r = tester.view.devicePixelRatio;
    final list = tester.getRect(find.byType(ListView));
    final from = list.center + const Offset(0, 100);
    final to = list.center - const Offset(0, 100);
    await surface.act(
      p.Swipe(from: p.Point(from.dx * r, from.dy * r), to: p.Point(to.dx * r, to.dy * r), durationMs: 300),
    );
    await tester.pumpAndSettle();
    expect(inView('Item 1'), isFalse);
  });

  check('a node that has gone is stale_ref; setText on a button is unsupported', (tester) async {
    await start(tester);
    await expectLater(
      surface.act(const p.Tap(node: 987654)),
      throwsA(isA<DriverException>().having((e) => e.code, 'code', 'stale_ref')),
    );
    await expectLater(
      surface.act(p.SetText(node: byId('signIn').node, text: 'x')),
      throwsA(isA<DriverException>().having((e) => e.code, 'code', 'unsupported')),
    );
    expect(heard.events, isEmpty, reason: 'the button was not pressed');
  });

  check('settled: a still screen settles; a spinner never does', (tester) async {
    await start(tester);
    expect(await surface.settle(const Duration(seconds: 1)), isTrue);
    semantics.dispose();
    await start(tester, busy: true);
    expect(await surface.settle(const Duration(milliseconds: 500)), isFalse);
    expect(surface.tree().settled, isFalse);
  });

  check('a screenshot: a PNG the size of the screen in its pixels', (tester) async {
    await start(tester);
    final png = (await tester.runAsync(() => surface.screenshot()))!;
    expect(png.sublist(0, 4), [0x89, 0x50, 0x4e, 0x47]);
    final header = ByteData.sublistView(png);
    expect(header.getUint32(16), tester.view.physicalSize.width.round());
    expect(header.getUint32(20), tester.view.physicalSize.height.round());
  });

  check('a finer screenshot: the same screen drawn with more pixels', (tester) async {
    await start(tester);
    final png = (await tester.runAsync(() => surface.screenshot(2)))!;
    final header = ByteData.sublistView(png);
    expect(header.getUint32(16), tester.view.physicalSize.width.round() * 2);
    expect(header.getUint32(20), tester.view.physicalSize.height.round() * 2);
  });
}
