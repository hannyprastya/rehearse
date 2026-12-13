import 'dart:io';

/// Starts the backend, and gives where the app syncs with it.
Future<Uri> startBackend() async {
  final backend = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
  backend.listen((request) {
    request.response
      ..headers.contentType = ContentType.json
      ..write('{"synced": true}')
      ..close();
  });
  return Uri.parse('http://127.0.0.1:${backend.port}/sync');
}
