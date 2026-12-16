import 'dart:async';
import 'dart:js_interop';
import 'dart:typed_data';

import 'package:web/web.dart' as web;

/// The driver's end of the socket to the runner, in the browser.
final class DriverSocket {
  DriverSocket._(this._socket, this._messages);
  final web.WebSocket _socket;
  final StreamController<Object?> _messages;

  /// Opens it, and waits until it is open.
  static Future<DriverSocket> connect(Uri uri) async {
    final socket = web.WebSocket(uri.toString())..binaryType = 'arraybuffer';
    final messages = StreamController<Object?>();
    final opened = Completer<void>();
    socket.onopen = ((web.Event _) {
      if (!opened.isCompleted) opened.complete();
    }).toJS;
    socket.onerror = ((web.Event _) {
      if (!opened.isCompleted) opened.completeError(StateError('the runner refused the connection'));
    }).toJS;
    socket.onclose = ((web.CloseEvent _) {
      if (!opened.isCompleted) opened.completeError(StateError('the connection closed'));
      messages.close();
    }).toJS;
    socket.onmessage = ((web.MessageEvent e) {
      final data = e.data;
      if (data.isA<JSString>()) messages.add((data as JSString).toDart);
    }).toJS;
    await opened.future;
    return DriverSocket._(socket, messages);
  }

  /// What arrives: text frames, as [String]. The runner sends no binary frames.
  Stream<Object?> get messages => _messages.stream;

  bool get isOpen => _socket.readyState == web.WebSocket.OPEN;

  void addText(String text) => _socket.send(text.toJS);

  void addBytes(Uint8List bytes) => _socket.send(bytes.toJS);

  Future<void> close() async => _socket.close();
}
