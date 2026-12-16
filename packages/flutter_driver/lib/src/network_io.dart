import 'dart:io';

import 'package:flutter/foundation.dart';

/// Takes the app offline, as if unplugged, for `network: offline`.
///
/// Two gates are installed around the app's zone before it starts:
///
/// - A socket gate ([IOOverrides]): while offline, every socket the app
///   opens fails at once, and the sockets it opened earlier are closed. This
///   covers `http://` and `ws://`, `HttpClient`, `package:http`, `dio`, and
///   raw sockets.
/// - A proxy gate ([HttpOverrides]): `https://` connections are opened by a
///   path that does not pass the socket gate, so while offline the HTTP client
///   is told to go through a proxy on this machine, and its connection to
///   that proxy is refused by the socket gate.
///
/// Overrides the app had installed before are kept and called. The driver's
/// own socket is opened outside these gates. What can't be reached: native
///   network stacks, other isolates, plugins, and HTTPS connections already
///   open when the switch is turned (they finish their current request).
final class NetworkSwitch {
  final ValueNotifier<bool> _online = ValueNotifier(true);
  final Set<Socket> _open = {};

  /// Whether the app is online. Listen to hear when it changes.
  ValueListenable<bool> get online => _online;

  bool get isOnline => _online.value;

  void set(bool online) {
    if (online == _online.value) return;
    _online.value = online;
    if (!online) {
      for (final s in _open.toList()) {
        s.destroy();
      }
      _open.clear();
    }
  }

  /// Runs [body] with both gates in place.
  R runGated<R>(R Function() body) {
    final io = _SocketGate(this, IOOverrides.current);
    final http = _ProxyGate(this, HttpOverrides.current);
    return IOOverrides.runWithIOOverrides(() => HttpOverrides.runWithHttpOverrides(body, http), io);
  }

  SocketException _refusal(Object? host, int port) => SocketException(
    'Rehearse has taken this app offline',
    osError: const OSError('Network is unreachable', 101),
    port: port,
  );

  Socket _track(Socket s) {
    if (!isOnline) {
      s.destroy();
      throw _refusal(s.remoteAddress.host, s.remotePort);
    }
    _open.add(s);
    s.done.then((_) => _open.remove(s), onError: (Object _) => _open.remove(s));
    return s;
  }
}

final class _SocketGate extends IOOverrides {
  _SocketGate(this._switch, this._previous);
  final NetworkSwitch _switch;
  final IOOverrides? _previous;

  @override
  Future<Socket> socketConnect(host, int port, {sourceAddress, int sourcePort = 0, Duration? timeout}) {
    if (!_switch.isOnline) return Future.error(_switch._refusal(host, port));
    final connecting =
        _previous?.socketConnect(host, port, sourceAddress: sourceAddress, sourcePort: sourcePort, timeout: timeout) ??
        super.socketConnect(host, port, sourceAddress: sourceAddress, sourcePort: sourcePort, timeout: timeout);
    return connecting.then(_switch._track);
  }

  @override
  Future<ConnectionTask<Socket>> socketStartConnect(host, int port, {sourceAddress, int sourcePort = 0}) {
    if (!_switch.isOnline) return Future.error(_switch._refusal(host, port));
    final starting =
        _previous?.socketStartConnect(host, port, sourceAddress: sourceAddress, sourcePort: sourcePort) ??
        super.socketStartConnect(host, port, sourceAddress: sourceAddress, sourcePort: sourcePort);
    return starting.then((task) => ConnectionTask.fromSocket(task.socket.then(_switch._track), task.cancel));
  }
}

final class _ProxyGate extends HttpOverrides {
  _ProxyGate(this._switch, this._previous);
  final NetworkSwitch _switch;
  final HttpOverrides? _previous;

  /// A port nothing is reached on: the socket gate refuses it first.
  static const _nowhere = 'PROXY 127.0.0.1:9';

  @override
  HttpClient createHttpClient(SecurityContext? context) =>
      _previous?.createHttpClient(context) ?? super.createHttpClient(context);

  @override
  String findProxyFromEnvironment(Uri url, Map<String, String>? environment) {
    if (!_switch.isOnline) return _nowhere;
    return _previous?.findProxyFromEnvironment(url, environment) ?? super.findProxyFromEnvironment(url, environment);
  }
}
