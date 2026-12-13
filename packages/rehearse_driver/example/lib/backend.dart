// The app's backend, for `network: offline` to have something real to cut
// off: a small server the app starts on this machine, or in a browser, the
// page's own server (any answer is one: the app only asks whether it got through).
export 'backend_io.dart' if (dart.library.js_interop) 'backend_web.dart';
