import 'dart:io';
import 'dart:typed_data';

/// The driver's end of the socket to the runner.
final class DriverSocket {
  DriverSocket._(this._socket);
  final WebSocket _socket;

  /// Opens it with an HTTP client of its own, made in the caller's zone: the
  /// driver calls this before the app runs, so no override the app installs,
  /// and none of the offline gates, can touch it.
  static Future<DriverSocket> connect(Uri uri) async =>
      DriverSocket._(await WebSocket.connect(uri.toString(), customClient: HttpClient()));

  /// What arrives: text frames as [String], binary ones as [List<int>].
  Stream<Object?> get messages => _socket;

  bool get isOpen => _socket.readyState == WebSocket.open;

  void addText(String text) => _socket.add(text);

  void addBytes(Uint8List bytes) => _socket.add(bytes);

  Future<void> close() => _socket.close();
}
