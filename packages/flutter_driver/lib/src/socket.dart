// The driver's WebSocket: `dart:io`'s in an app, the browser's in a web app.
export 'socket_io.dart' if (dart.library.js_interop) 'socket_web.dart';
