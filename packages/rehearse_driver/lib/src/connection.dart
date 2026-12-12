import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'errors.dart';
import 'protocol.dart' as p;

/// Answers one request. Returns the result; throws [DriverException],
/// [UnknownMethod] or [FormatException] (bad parameters) to fail it.
typedef Handler = Future<Object?> Function(String method, Object? params, int id);

/// The driver's end of the socket: JSON-RPC 2.0, with the driver answering.
///
/// Requests are answered as they come, each on its own, so a `ping` is
/// answered while a `settle` waits. What the driver sends goes out in the
/// order it is sent: notifications a call causes, then the call's answer.
final class Connection {
  Connection(this._socket);

  final WebSocket _socket;

  /// Opens the socket. [client] is the HTTP client to open it with: the
  /// driver makes its own before the app starts, so no override the app
  /// installs can touch the driver's connection.
  static Future<Connection> open(Uri uri, {HttpClient? client}) async {
    final socket = await WebSocket.connect(uri.toString(), customClient: client);
    return Connection(socket);
  }

  bool get isOpen => _socket.readyState == WebSocket.open;

  void notify(p.DriverEvent event) => _send(p.RpcMessage.notification(event.method, event.params));

  /// Sends a picture for request [id]: the id as 8 bytes, big-endian, then
  /// the PNG. The request's answer must follow it.
  void picture(int id, Uint8List png) {
    final frame = Uint8List(p.screenshotIdBytes + png.length);
    ByteData.sublistView(frame).setUint64(0, id);
    frame.setRange(p.screenshotIdBytes, frame.length, png);
    if (isOpen) _socket.add(frame);
  }

  void _send(p.RpcMessage message) {
    if (isOpen) _socket.add(jsonEncode(message.toJson()));
  }

  /// Answers requests until the runner closes the socket.
  Future<void> serve(Handler handle) async {
    await for (final data in _socket) {
      if (data is! String) continue;
      final p.RpcMessage message;
      try {
        message = p.RpcMessage.fromJson(jsonDecode(data));
      } on FormatException {
        continue; // not JSON-RPC: nothing to answer
      }
      if (!message.isRequest) continue;
      unawaited(_answer(message, handle));
    }
  }

  Future<void> _answer(p.RpcMessage request, Handler handle) async {
    final id = request.id!;
    p.RpcMessage reply;
    try {
      reply = p.RpcMessage.response(id, await handle(request.method!, request.params, id));
    } on DriverException catch (e) {
      reply = p.RpcMessage.failure(id, p.RpcError(p.RpcCodes.rehearse, e.message, {'code': e.code}));
    } on UnknownMethod catch (e) {
      reply = p.RpcMessage.failure(id, p.RpcError(p.RpcCodes.methodNotFound, e.toString()));
    } on FormatException catch (e) {
      reply = p.RpcMessage.failure(id, p.RpcError(p.RpcCodes.invalidParams, e.message));
    } catch (e) {
      reply = p.RpcMessage.failure(
        id,
        p.RpcError(p.RpcCodes.rehearse, 'the driver failed: $e', {'code': p.ErrorCodes.internal}),
      );
    }
    _send(reply);
  }

  Future<void> close() => _socket.close();
}
