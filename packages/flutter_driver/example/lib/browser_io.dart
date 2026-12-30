// Only the web shows the buttons for these.
Future<List<(String name, String text)>> chooseFromLooseField() =>
    throw UnsupportedError("a page's file field is for the web");

bool openTab() => throw UnsupportedError('a new tab is for the web');
