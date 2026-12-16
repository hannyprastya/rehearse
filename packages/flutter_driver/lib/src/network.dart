// The offline switch: `dart:io`'s gates in an app, the browser's in a web app.
export 'network_io.dart' if (dart.library.js_interop) 'network_web.dart';
