// The protocol between Rehearse's runner and this driver, as data: no I/O.
//
// It mirrors `crates/rehearse-protocol`. Both ends read and write every
// example in `crates/rehearse-protocol/vectors/`, so they can't drift. A
// field this side doesn't know is ignored, never refused.

/// The protocol version this driver speaks.
const String protocolVersion = 'rehearse/1';

/// The query parameters that carry the run's token and the app's name when
/// the driver opens its socket.
const String queryToken = 'token';
const String queryName = 'name';

/// A screenshot travels as a binary frame: the request's id as an 8-byte
/// big-endian unsigned integer, then the PNG.
const int screenshotIdBytes = 8;

typedef Json = Map<String, Object?>;

/// Method names, as the runner calls them.
abstract final class Methods {
  static const hello = 'hello';
  static const ping = 'ping';
  static const tree = 'tree';
  static const act = 'act';
  static const settle = 'settle';
  static const screenshot = 'screenshot';
  static const network = 'network';
  static const texts = 'texts';
  static const clipboard = 'clipboard';
}

/// Notification names, sent by the driver.
abstract final class Notifications {
  static const log = 'log';
  static const error = 'error';
  static const changed = 'changed';
  static const lifecycle = 'lifecycle';
}

/// The error codes a driver can give, in `error.data.code`.
abstract final class ErrorCodes {
  static const noMatch = 'no_match';
  static const staleRef = 'stale_ref';
  static const unsupported = 'unsupported';
  static const internal = 'internal';
}

/// JSON-RPC's own error numbers.
abstract final class RpcCodes {
  static const methodNotFound = -32601;
  static const invalidParams = -32602;

  /// Every error Rehearse names in `data.code`.
  static const rehearse = -32000;
}

/// What the driver can do, told in `hello`.
abstract final class Abilities {
  static const tree = 'tree';
  static const act = 'act';
  static const settle = 'settle';
  static const screenshot = 'screenshot';
  static const network = 'network';
  static const logs = 'logs';
  static const texts = 'texts';
  static const lifecycle = 'lifecycle';
  static const clipboard = 'clipboard';
}

// Reading helpers. A wrong type is a FormatException, which the driver
// answers as invalid parameters.

Json _map(Object? v, String what) {
  if (v is Map<String, Object?>) return v;
  if (v is Map) return v.cast<String, Object?>();
  throw FormatException('$what must be an object');
}

T _req<T>(Json j, String key) {
  final v = j[key];
  if (v is T) return v;
  throw FormatException(v == null ? '`$key` is missing' : '`$key` has the wrong type');
}

T? _opt<T>(Json j, String key) {
  final v = j[key];
  if (v == null || v is T) return v as T?;
  throw FormatException('`$key` has the wrong type');
}

double _double(Json j, String key) => _req<num>(j, key).toDouble();

List<String> _strings(Json j, String key) {
  final v = j[key];
  if (v == null) return const [];
  if (v is List) return [for (final s in v) s is String ? s : throw FormatException('`$key` must hold strings')];
  throw FormatException('`$key` must be a list');
}

/// A number as JSON: whole numbers as integers, so `200` stays `200`.
num _out(double v) => v == v.truncateToDouble() && v.abs() < 9007199254740992 ? v.toInt() : v;

/// A point on screen, in the screen's pixels.
final class Point {
  const Point(this.x, this.y);
  final double x;
  final double y;

  factory Point.fromJson(Object? json) {
    final j = _map(json, 'a point');
    return Point(_double(j, 'x'), _double(j, 'y'));
  }

  Json toJson() => {'x': _out(x), 'y': _out(y)};

  @override
  String toString() => '($x, $y)';
}

/// A rectangle on screen, in the screen's pixels.
final class Rect {
  const Rect(this.x, this.y, this.width, this.height);
  final double x;
  final double y;
  final double width;
  final double height;

  factory Rect.fromJson(Object? json) {
    final j = _map(json, 'a rect');
    return Rect(_double(j, 'x'), _double(j, 'y'), _double(j, 'width'), _double(j, 'height'));
  }

  Json toJson() => {'x': _out(x), 'y': _out(y), 'width': _out(width), 'height': _out(height)};
}

/// A screen's size in pixels, and how many pixels make one logical pixel.
final class Size {
  const Size(this.width, this.height, this.scale);
  final double width;
  final double height;
  final double scale;

  factory Size.fromJson(Object? json) {
    final j = _map(json, 'a size');
    return Size(_double(j, 'width'), _double(j, 'height'), _opt<num>(j, 'scale')?.toDouble() ?? 1);
  }

  Json toJson() => {'width': _out(width), 'height': _out(height), 'scale': _out(scale)};
}

/// An element's states. `null` means it has no such state: a label is
/// neither checked nor unchecked.
final class States {
  const States({this.enabled, this.checked, this.focused, this.selected, this.obscured});
  final bool? enabled;
  final bool? checked;
  final bool? focused;
  final bool? selected;

  /// A field that hides what is typed into it, as for a password.
  final bool? obscured;

  bool get isEmpty => enabled == null && checked == null && focused == null && selected == null && obscured == null;

  factory States.fromJson(Object? json) {
    if (json == null) return const States();
    final j = _map(json, 'states');
    return States(
      enabled: _opt<bool>(j, 'enabled'),
      checked: _opt<bool>(j, 'checked'),
      focused: _opt<bool>(j, 'focused'),
      selected: _opt<bool>(j, 'selected'),
      obscured: _opt<bool>(j, 'obscured'),
    );
  }

  Json toJson() => {
    'enabled': ?enabled,
    'checked': ?checked,
    'focused': ?focused,
    'selected': ?selected,
    'obscured': ?obscured,
  };
}

/// One element on screen, as every driver reports it.
final class Element {
  const Element({
    required this.node,
    this.parent,
    this.id,
    this.role,
    this.label,
    this.value,
    this.hint,
    this.states = const States(),
    required this.rect,
    this.hidden = false,
    this.actions = const [],
  });

  /// The driver's handle for it.
  final int node;

  /// The element it sits in, if any.
  final int? parent;

  /// The identifier the app gave it.
  final String? id;
  final String? role;
  final String? label;
  final String? value;
  final String? hint;
  final States states;
  final Rect rect;

  /// The tree marks it hidden, or nothing of it is inside the view.
  final bool hidden;

  /// The actions it accepts.
  final List<String> actions;

  factory Element.fromJson(Object? json) {
    final j = _map(json, 'an element');
    return Element(
      node: _req<int>(j, 'node'),
      parent: _opt<int>(j, 'parent'),
      id: _opt<String>(j, 'id'),
      role: _opt<String>(j, 'role'),
      label: _opt<String>(j, 'label'),
      value: _opt<String>(j, 'value'),
      hint: _opt<String>(j, 'hint'),
      states: States.fromJson(j['states']),
      rect: Rect.fromJson(j['rect']),
      hidden: _opt<bool>(j, 'hidden') ?? false,
      actions: _strings(j, 'actions'),
    );
  }

  Json toJson() => {
    'node': node,
    'parent': ?parent,
    'id': ?id,
    'role': ?role,
    'label': ?label,
    'value': ?value,
    'hint': ?hint,
    if (!states.isEmpty) 'states': states.toJson(),
    'rect': rect.toJson(),
    if (hidden) 'hidden': true,
    if (actions.isNotEmpty) 'actions': actions,
  };
}

/// What is on screen, in tree order: a parent before its children.
final class Tree {
  const Tree(this.elements, {required this.settled, this.origin});
  final List<Element> elements;

  /// Whether the screen was settled when the tree was taken.
  final bool settled;

  /// Where the app's view starts on the screen, in the screen's pixels, when
  /// that isn't the screen's corner: an Android app in split screen or in a
  /// window of its own. The elements' rectangles are the view's.
  final Point? origin;

  factory Tree.fromJson(Object? json) {
    final j = _map(json, 'a tree');
    final elements = _req<List<Object?>>(j, 'elements');
    final origin = j['origin'];
    return Tree(
      [for (final e in elements) Element.fromJson(e)],
      settled: _opt<bool>(j, 'settled') ?? false,
      origin: origin == null ? null : Point.fromJson(origin),
    );
  }

  Json toJson() => {
    'settled': settled,
    if (origin != null) 'origin': origin!.toJson(),
    'elements': [for (final e in elements) e.toJson()],
  };
}

/// The answer to `hello`.
final class Hello {
  const Hello({
    required this.driver,
    required this.version,
    required this.protocols,
    required this.platform,
    this.locale,
    required this.screen,
    required this.abilities,
    required this.actions,
  });

  final String driver;
  final String version;
  final List<String> protocols;

  /// `windows`, `macos`, `linux`, `android`, `ios` or `web`.
  final String platform;

  /// The language the app is showing, such as `en` or `de-CH`.
  final String? locale;
  final Size screen;
  final List<String> abilities;

  /// The actions `act` accepts.
  final List<String> actions;

  factory Hello.fromJson(Object? json) {
    final j = _map(json, 'hello');
    return Hello(
      driver: _req<String>(j, 'driver'),
      version: _req<String>(j, 'version'),
      protocols: _strings(j, 'protocols'),
      platform: _req<String>(j, 'platform'),
      locale: _opt<String>(j, 'locale'),
      screen: Size.fromJson(j['screen']),
      abilities: _strings(j, 'abilities'),
      actions: _strings(j, 'actions'),
    );
  }

  Json toJson() => {
    'driver': driver,
    'version': version,
    'protocols': protocols,
    'platform': platform,
    'locale': ?locale,
    'screen': screen.toJson(),
    'abilities': abilities,
    'actions': actions,
  };
}

/// The answer to `settle`.
final class Settled {
  const Settled(this.settled);
  final bool settled;

  factory Settled.fromJson(Object? json) => Settled(_req<bool>(_map(json, 'settled'), 'settled'));

  Json toJson() => {'settled': settled};
}

enum Direction {
  up,
  down,
  left,
  right;

  static Direction parse(String s) =>
      values.firstWhere((d) => d.name == s, orElse: () => throw FormatException('unknown direction `$s`'));
}

/// What `act` does. Every action names its target: a node from the last
/// tree, or a point on screen.
sealed class Action {
  const Action();

  /// The action's name, as `act` and `hello` spell it.
  String get name;

  Json toJson();

  /// Every action this protocol version has, as `hello` lists them.
  static const names = [
    'tap',
    'doubleTap',
    'longPress',
    'setText',
    'type',
    'erase',
    'scroll',
    'swipe',
    'key',
    'hideKeyboard',
    'setClipboard',
    'paste',
  ];

  factory Action.fromJson(Object? json) {
    final j = _map(json, 'an action');
    final name = _req<String>(j, 'action');
    Point? point() => j['point'] == null ? null : Point.fromJson(j['point']);
    return switch (name) {
      'tap' => Tap(node: _opt<int>(j, 'node'), point: point()),
      'doubleTap' => Tap(node: _opt<int>(j, 'node'), point: point(), twice: true),
      'longPress' => LongPress(node: _opt<int>(j, 'node'), point: point(), durationMs: _opt<int>(j, 'durationMs')),
      'setText' => SetText(node: _req<int>(j, 'node'), text: _req<String>(j, 'text')),
      'type' => TypeText(_req<String>(j, 'text')),
      'erase' => Erase(_req<int>(j, 'count')),
      'scroll' => Scroll(node: _opt<int>(j, 'node'), direction: Direction.parse(_req<String>(j, 'direction'))),
      'swipe' => Swipe(
        node: _opt<int>(j, 'node'),
        from: Point.fromJson(j['from']),
        to: Point.fromJson(j['to']),
        durationMs: _req<int>(j, 'durationMs'),
      ),
      'key' => Key(_req<String>(j, 'key')),
      'hideKeyboard' => const HideKeyboard(),
      'setClipboard' => SetClipboard(_req<String>(j, 'text')),
      'paste' => const Paste(),
      _ => throw FormatException('unknown action `$name`'),
    };
  }
}

/// A tap, or a double tap, at the centre of a node (scrolled into view
/// first), or at a point.
final class Tap extends Action {
  const Tap({this.node, this.point, this.twice = false});
  final int? node;
  final Point? point;
  final bool twice;

  @override
  String get name => twice ? 'doubleTap' : 'tap';

  @override
  Json toJson() => {'action': name, 'node': ?node, 'point': ?point?.toJson()};
}

final class LongPress extends Action {
  const LongPress({this.node, this.point, this.durationMs});
  final int? node;
  final Point? point;
  final int? durationMs;

  @override
  String get name => 'longPress';

  @override
  Json toJson() => {'action': name, 'node': ?node, 'point': ?point?.toJson(), 'durationMs': ?durationMs};
}

/// Focuses a field, then replaces its text.
final class SetText extends Action {
  const SetText({required this.node, required this.text});
  final int node;
  final String text;

  @override
  String get name => 'setText';

  @override
  Json toJson() => {'action': name, 'node': node, 'text': text};
}

/// Types into the field that has the focus.
final class TypeText extends Action {
  const TypeText(this.text);
  final String text;

  @override
  String get name => 'type';

  @override
  Json toJson() => {'action': name, 'text': text};
}

/// Removes characters before the cursor of the focused field.
final class Erase extends Action {
  const Erase(this.count);
  final int count;

  @override
  String get name => 'erase';

  @override
  Json toJson() => {'action': name, 'count': count};
}

/// Scrolls the nearest scrollable at, or around, a node; or the screen.
final class Scroll extends Action {
  const Scroll({this.node, required this.direction});
  final int? node;
  final Direction direction;

  @override
  String get name => 'scroll';

  @override
  Json toJson() => {'action': name, 'node': ?node, 'direction': direction.name};
}

final class Swipe extends Action {
  const Swipe({this.node, required this.from, required this.to, required this.durationMs});

  /// The element it starts on, when it starts on one: it starts where that can be touched, and
  /// goes as far as from [from] to [to].
  final int? node;
  final Point from;
  final Point to;
  final int durationMs;

  @override
  String get name => 'swipe';

  @override
  Json toJson() => {'action': name, 'node': ?node, 'from': from.toJson(), 'to': to.toJson(), 'durationMs': durationMs};
}

/// A key or a shortcut: `enter`, `tab`, `escape`, `ctrl+s`.
final class Key extends Action {
  const Key(this.key);
  final String key;

  @override
  String get name => 'key';

  @override
  Json toJson() => {'action': name, 'key': key};
}

/// Puts the on-screen keyboard away, and the focus with it.
final class HideKeyboard extends Action {
  const HideKeyboard();

  @override
  String get name => 'hideKeyboard';

  @override
  Json toJson() => {'action': name};
}

/// Puts text on the clipboard, as a person copying it would.
final class SetClipboard extends Action {
  const SetClipboard(this.text);
  final String text;

  @override
  String get name => 'setClipboard';

  @override
  Json toJson() => {'action': name, 'text': text};
}

/// What the driver tells the runner without being asked.
sealed class DriverEvent {
  const DriverEvent();

  /// The notification's method.
  String get method;

  /// The notification's params.
  Json get params;

  /// As the vectors write it: the params, tagged with `event`.
  Json toJson() => {'event': method, ...params};

  factory DriverEvent.fromJson(Object? json) {
    final j = _map(json, 'an event');
    final event = _req<String>(j, 'event');
    return switch (event) {
      Notifications.changed => const Changed(),
      Notifications.log => Log(_req<String>(j, 'level'), _req<String>(j, 'message')),
      Notifications.error => AppError(_req<String>(j, 'message'), _opt<String>(j, 'stack')),
      Notifications.lifecycle => LifecycleChanged(_req<String>(j, 'state')),
      _ => throw FormatException('unknown event `$event`'),
    };
  }
}

/// The tree changed: the runner looks again for a selector it waits on.
final class Changed extends DriverEvent {
  const Changed();
  @override
  String get method => Notifications.changed;
  @override
  Json get params => const {};
}

/// A line the app printed. `level` is `debug`, `info`, `warning` or `error`.
final class Log extends DriverEvent {
  const Log(this.level, this.message);
  final String level;
  final String message;
  @override
  String get method => Notifications.log;
  @override
  Json get params => {'level': level, 'message': message};
}

/// An uncaught error.
final class AppError extends DriverEvent {
  const AppError(this.message, [this.stack]);
  final String message;
  final String? stack;
  @override
  String get method => Notifications.error;
  @override
  Json get params => {'message': message, 'stack': ?stack};
}

/// `resumed`, `inactive`, `hidden`, `paused` or `detached`.
final class LifecycleChanged extends DriverEvent {
  const LifecycleChanged(this.state);
  final String state;
  @override
  String get method => Notifications.lifecycle;
  @override
  Json get params => {'state': state};
}

/// A JSON-RPC error object. `data.code` carries Rehearse's error code.
final class RpcError {
  const RpcError(this.code, this.message, [this.data]);
  final int code;
  final String message;
  final Json? data;

  factory RpcError.fromJson(Object? json) {
    final j = _map(json, 'an error');
    final data = j['data'];
    return RpcError(_req<int>(j, 'code'), _req<String>(j, 'message'), data == null ? null : _map(data, 'data'));
  }

  Json toJson() => {'code': code, 'message': message, 'data': ?data};
}

/// Any JSON-RPC 2.0 message.
final class RpcMessage {
  const RpcMessage({this.id, this.method, this.params, this.result, this.error});
  final int? id;
  final String? method;
  final Object? params;
  final Object? result;
  final RpcError? error;

  bool get isRequest => id != null && method != null;

  factory RpcMessage.fromJson(Object? json) {
    final j = _map(json, 'a message');
    if (j['jsonrpc'] != '2.0') throw const FormatException('not JSON-RPC 2.0');
    final error = j['error'];
    return RpcMessage(
      id: _opt<int>(j, 'id'),
      method: _opt<String>(j, 'method'),
      params: j['params'],
      result: j['result'],
      error: error == null ? null : RpcError.fromJson(error),
    );
  }

  factory RpcMessage.response(int id, Object? result) =>
      RpcMessage(id: id, result: result ?? const <String, Object?>{});
  factory RpcMessage.failure(int id, RpcError error) => RpcMessage(id: id, error: error);
  factory RpcMessage.notification(String method, Json params) => RpcMessage(method: method, params: params);

  Json toJson() => {
    'jsonrpc': '2.0',
    'id': ?id,
    'method': ?method,
    'params': ?params,
    'result': ?result,
    'error': ?error?.toJson(),
  };
}

/// Types what the clipboard holds into the field that has the focus, as a person pasting would.
final class Paste extends Action {
  const Paste();

  @override
  String get name => 'paste';

  @override
  Json toJson() => {'action': name};
}
