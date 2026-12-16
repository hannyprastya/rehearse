// A web view's page: on the web, an element of the page itself (a platform
// view), since a browser has no web view to embed; elsewhere none is made here.
export 'page_view_io.dart' if (dart.library.js_interop) 'page_view_web.dart';
