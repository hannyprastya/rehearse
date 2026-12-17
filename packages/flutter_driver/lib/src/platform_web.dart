import 'package:web/web.dart' as web;

import 'launch.dart';

/// The run's settings, as the runner hands them to a web app: after the `#`
/// in the page's address, `#REHEARSE_URL=…&REHEARSE_TOKEN=…&REHEARSE_NAME=…`
/// (in its query, `?REHEARSE_URL=…`, from a runner before). Read once, they
/// are taken out of the address, so neither the app's router nor its history
/// sees them, and the fragment the app had is put back.
Map<String, String> launchValues() {
  final base = Uri.base;
  final fragment = readFragment(base.fragment);
  if (fragment.values.isNotEmpty) {
    final query = base.hasQuery ? '?${base.query}' : '';
    final hash = fragment.rest.isEmpty ? '' : '#${fragment.rest}';
    web.window.history.replaceState(null, '', '${base.path}$query$hash');
  }
  return {...base.queryParameters, ...fragment.values};
}

/// A web app is never Android's.
bool get runsOnAndroid => false;

/// The platform's name, as `hello` says it.
String get platformName => 'web';

/// Keeps the app at full speed while it is driven: the browser is started so that it does.
void stayAwake() {}

/// A web page has no cable: it dials only its own machine.
Future<bool> cablePeer(String host) async => false;
