// What differs by where the app runs: how the run's settings arrive, and the platform's name.
export 'platform_io.dart' if (dart.library.js_interop) 'platform_web.dart';
