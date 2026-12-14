/// The run's settings, as the runner hands them to a web app: in the page's
/// address, `?REHEARSE_URL=…&REHEARSE_TOKEN=…&REHEARSE_NAME=…`.
Map<String, String> launchValues() => Uri.base.queryParameters;

/// A web app is never Android's.
bool get runsOnAndroid => false;

/// The platform's name, as `hello` says it.
String get platformName => 'web';

/// Keeps the app at full speed while it is driven: the browser is started so that it does.
void stayAwake() {}
