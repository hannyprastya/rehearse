import 'dart:async';
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart' show Clipboard;
import 'package:flutter/rendering.dart';
import 'package:flutter/scheduler.dart';
import 'package:flutter/widgets.dart';

import 'android_launch.dart';
import 'connection.dart';
import 'errors.dart';
import 'launch.dart';
import 'network.dart';
import 'platform.dart';
import 'protocol.dart' as p;
import 'surface.dart';

/// Gives the words for a translation key, for an app whose words come at
/// run time rather than from translation files. Null when it has none.
typedef TextsCallback = String? Function(String key);

/// Starts an app so Rehearse can drive it.
///
/// ```dart
/// // lib/main_rehearse.dart: the test build's entry
/// import 'package:rehearse_driver/rehearse_driver.dart';
/// import 'main.dart' as app;
///
/// void main(List<String> args) => RehearseDriver.run(app.main, args: args);
/// ```
abstract final class RehearseDriver {
  /// This driver's version, told to the runner in `hello`.
  static const String version = '1.2.0';

  static final NetworkSwitch _network = NetworkSwitch();

  /// Whether a flow has the app online. An app that syncs when the network
  /// comes back can listen to this in its test entry; `network: offline`
  /// turns it false.
  static ValueListenable<bool> get network => _network.online;

  /// Runs [main] (the app's own `main`, with or without its arguments) under
  /// the driver.
  ///
  /// The runner hands over where to dial as the app starts: environment
  /// variables on a desktop, extras in the launching intent on Android, or
  /// `REHEARSE_URL=…` arguments; those arguments are taken out before [main]
  /// sees [args]. Started by hand,
  /// with no runner to dial, the driver stays off and the app runs as usual.
  ///
  /// The app's main must initialize Flutter's binding, if it does so itself,
  /// before its first `await`.
  static Future<void> run(Function main, {List<String> args = const [], TextsCallback? texts}) async {
    var read = readLaunch(launchValues(), args);
    if (read.settings == null && read.problem == null && runsOnAndroid) {
      // On Android the settings come in the launching intent, through the
      // driver's Android part.
      final intent = await askAndroid();
      if (intent != null) read = readLaunch(intent.values, [...args, ...intent.args]);
    }
    if (read.problem != null) _say(read.problem!);
    final settings = read.settings;
    if (settings == null) {
      final running = _call(main, read.appArgs);
      if (running is Future) await running;
      return;
    }
    await _Driver(settings, texts, _network).start(main, read.appArgs);
  }
}

/// Tells whoever reads the app's output (its console; logcat on Android)
/// about the driver itself. Printed outside the app's zone, so it is not
/// taken for one of the app's own lines.
void _say(String message) => Zone.root.print('rehearse_driver: $message');

Object? _call(Function main, List<String> args) {
  if (main is dynamic Function(List<String>)) return main(args);
  if (main is dynamic Function()) return main();
  throw ArgumentError.value(main, 'main', 'must take no arguments, or a List<String>');
}

final class _Driver with WidgetsBindingObserver {
  _Driver(this._settings, this._texts, this._network);

  final LaunchSettings _settings;
  final TextsCallback? _texts;
  final NetworkSwitch _network;
  final Surface _surface = Surface(wait: (d) => Future<void>.delayed(d));

  Connection? _connection;
  late final Zone _appZone;
  SemanticsHandle? _semantics;
  final Set<SemanticsOwner> _watched = {};
  final List<p.DriverEvent> _early = [];

  /// The runner could not be reached, or has gone: what the app prints goes
  /// to its console again.
  bool _gone = false;

  FlutterExceptionHandler? _flutterHook;
  ui.ErrorCallback? _platformHook;

  Future<void> start(Function main, List<String> args) async {
    // The driver's own connection, opened here, outside the gates and before
    // the app runs, so nothing the app installs can touch it.
    final connecting = _connect();

    // A field's cursor fades in and out on iOS and macOS, so a screen with one
    // focused would never be still: while a runner drives, it only shows.
    EditableText.debugDeterministicCursor = true;
    stayAwake();

    _network.runGated(
      () => runZoned(
        () {
          _appZone = Zone.current;
          _call(main, args);
          _attach();
        },
        zoneSpecification: ZoneSpecification(
          // While a runner listens, what the app prints goes to it alone: the
          // runner also reads the app's console, and would hear it twice.
          print: (self, parent, zone, line) {
            if (_gone) {
              parent.print(zone, line);
            } else {
              _emit(p.Log('info', line));
            }
          },
        ),
      ),
    );

    final connection = await connecting;
    if (connection == null) {
      _gone = true;
      for (final e in _early) {
        if (e is p.Log) Zone.root.print(e.message);
      }
      _early.clear();
      return;
    }
    _connection = connection;
    for (final e in _early) {
      connection.notify(e);
    }
    _early.clear();
    // Requests are handled in the app's zone, so what the app prints while
    // handling a tap is the app's, and is heard.
    await connection.serve((method, params, id) => _appZone.run(() => _handle(method, params, id)));
    _gone = true;
    _connection = null;
    _semantics?.dispose();
  }

  Future<Connection?> _connect() async {
    // An address that isn't this machine's is dialled only when it is the Mac on this iPhone's cable.
    if (_settings.overCable && !await cablePeer(_settings.url.host)) {
      _say(
        'the runner at ${_settings.url} is neither this machine nor the Mac at the other end of this '
        "device's cable, so the driver stays off",
      );
      return null;
    }
    Object? last;
    for (var attempt = 0; attempt < 3; attempt++) {
      try {
        return await Connection.open(_settings.dialUri);
      } catch (e) {
        last = e;
        await Future<void>.delayed(const Duration(milliseconds: 300));
      }
    }
    _say('could not reach the runner at ${_settings.url}: $last');
    return null;
  }

  /// Once the app's main has run: semantics on, and the driver listening.
  void _attach() {
    final binding = WidgetsFlutterBinding.ensureInitialized();
    _semantics = SemanticsBinding.instance.ensureSemantics();
    binding.addObserver(this);
    SchedulerBinding.instance.addPersistentFrameCallback((_) => _watchSemantics());
    _wrapHooks();
    binding.waitUntilFirstFrameRasterized.then((_) => _wrapHooks());
  }

  void _emit(p.DriverEvent event) {
    final c = _connection;
    if (_gone) return;
    if (c != null) {
      c.notify(event);
    } else if (_early.length < 500) {
      _early.add(event);
    }
  }

  void _watchSemantics() {
    for (final view in RendererBinding.instance.renderViews) {
      final owner = view.owner?.semanticsOwner;
      if (owner != null && _watched.add(owner)) owner.addListener(_changed);
    }
  }

  void _changed() => _emit(const p.Changed());

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) => _emit(p.LifecycleChanged(state.name));

  /// Hears uncaught errors without replacing the app's own handlers
  /// (Crashlytics, Sentry): each is wrapped and still called. Run again
  /// whenever the app may have installed one since.
  void _wrapHooks() {
    if (FlutterError.onError != _flutterHook) {
      final previous = FlutterError.onError;
      _flutterHook = (details) {
        _emit(p.AppError(details.exceptionAsString(), details.stack?.toString()));
        previous?.call(details);
      };
      FlutterError.onError = _flutterHook;
    }
    final dispatcher = ui.PlatformDispatcher.instance;
    if (dispatcher.onError != _platformHook) {
      final previous = dispatcher.onError;
      _platformHook = (error, stack) {
        _emit(p.AppError(error.toString(), stack.toString()));
        return previous?.call(error, stack) ?? false;
      };
      dispatcher.onError = _platformHook;
    }
  }

  Future<Object?> _handle(String method, Object? params, int id) async {
    _wrapHooks();
    switch (method) {
      case p.Methods.hello:
        return (await _hello()).toJson();
      case p.Methods.ping:
        return const <String, Object?>{};
      case p.Methods.tree:
        final tree = _surface.tree();
        // A platform view's insides are read from the screen, so where the
        // app's view is on it matters: the Android part says.
        if (!runsOnAndroid || !tree.elements.any((e) => e.role == 'platformView')) return tree.toJson();
        return p.Tree(tree.elements, settled: tree.settled, origin: await askViewOrigin()).toJson();
      case p.Methods.act:
        await _surface.act(p.Action.fromJson(params));
        return const <String, Object?>{};
      case p.Methods.settle:
        final budget = _param<num>(params, 'budgetMs');
        return p.Settled(await _surface.settle(Duration(milliseconds: budget.toInt()))).toJson();
      case p.Methods.screenshot:
        final asked = params is Map ? params['scale'] : null;
        final scale = asked is num ? asked.toDouble().clamp(1.0, 4.0) : 1.0;
        final png = await _surface.screenshot(scale);
        _connection?.picture(id, png);
        return {'bytes': png.length, 'scale': scale};
      case p.Methods.network:
        _network.set(_param<bool>(params, 'online'));
        return const <String, Object?>{};
      case p.Methods.texts:
        final texts = _texts;
        if (texts == null) {
          throw const DriverException(p.ErrorCodes.unsupported, 'the app gives no words at run time: pass `texts:`');
        }
        final keys = _param<List<Object?>>(params, 'keys');
        return {
          'texts': {for (final k in keys.whereType<String>()) k: texts(k)},
        };
      case p.Methods.clipboard:
        final data = await Clipboard.getData(Clipboard.kTextPlain);
        return {'text': data?.text};
      default:
        throw UnknownMethod(method);
    }
  }

  Future<p.Hello> _hello() async {
    // The language and the screen are known once the first frame is drawn.
    await WidgetsBinding.instance.waitUntilFirstFrameRasterized.timeout(const Duration(seconds: 3), onTimeout: () {});
    final view = ui.PlatformDispatcher.instance.implicitView ?? ui.PlatformDispatcher.instance.views.first;
    return p.Hello(
      driver: 'rehearse_driver',
      version: RehearseDriver.version,
      protocols: const [p.protocolVersion],
      platform: platformName,
      locale: _locale().toLanguageTag(),
      screen: p.Size(view.physicalSize.width, view.physicalSize.height, view.devicePixelRatio),
      abilities: [
        p.Abilities.tree,
        p.Abilities.act,
        p.Abilities.settle,
        p.Abilities.screenshot,
        p.Abilities.network,
        p.Abilities.logs,
        p.Abilities.lifecycle,
        p.Abilities.clipboard,
        if (_texts != null) p.Abilities.texts,
      ],
      actions: p.Action.names,
    );
  }

  /// The language the app shows: its outermost `Localizations`, else the
  /// device's.
  ui.Locale _locale() {
    ui.Locale? found;
    void visit(Element e) {
      if (found != null) return;
      final w = e.widget;
      if (w is Localizations) {
        found = w.locale;
        return;
      }
      e.visitChildren(visit);
    }

    WidgetsBinding.instance.rootElement?.visitChildren(visit);
    return found ?? ui.PlatformDispatcher.instance.locale;
  }
}

T _param<T>(Object? params, String key) {
  final v = params is Map ? params[key] : null;
  if (v is T) return v;
  throw FormatException(v == null ? '`$key` is missing' : '`$key` has the wrong type');
}
