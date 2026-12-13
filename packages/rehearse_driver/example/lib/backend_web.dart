/// In a browser, the page's own server stands in for the backend.
Future<Uri> startBackend() async => Uri.base.resolve('sync');
