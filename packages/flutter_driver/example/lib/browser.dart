// What only a browser has: a file field of the page's own, and a new tab.
export 'browser_io.dart' if (dart.library.js_interop) 'browser_web.dart';
