import 'dart:convert';

import 'protocol.dart';

/// The names under which the runner hands an app its settings at launch:
/// environment variables on a desktop and an iOS simulator, or `NAME=value` arguments to the
/// Dart entry point where there are no environment variables to set
/// (Android, through the launch intent).
abstract final class LaunchNames {
  static const url = 'REHEARSE_URL';
  static const token = 'REHEARSE_TOKEN';
  static const name = 'REHEARSE_NAME';
  static const all = [url, token, name];

  /// The app's own arguments as a JSON list, where the system hands Dart's
  /// entry point none of them (iOS).
  static const args = 'REHEARSE_ARGS';
}

/// Where to dial, and as whom.
final class LaunchSettings {
  const LaunchSettings({required this.url, required this.token, required this.name});

  /// The runner's WebSocket address: on this machine, or on a real iPhone the Mac at the other
  /// end of its cable ([overCable]).
  final Uri url;

  /// Whether [url] is the Mac at the other end of a real iPhone's cable, which the driver makes
  /// sure of before it dials ([cablePeer]): not this machine.
  bool get overCable => !isLoopback(url.host);
  final String token;

  /// The app's name in the flow.
  final String name;

  /// The address to open, with the token and the name in its query.
  Uri get dialUri => url.replace(queryParameters: {...url.queryParameters, queryToken: token, queryName: name});

  @override
  String toString() => 'LaunchSettings($url, name: $name, token: ***)';
}

/// What reading the launch settings found.
final class LaunchRead {
  const LaunchRead({this.settings, required this.appArgs, this.problem});

  /// Where to dial; null when the app was not started by a runner, or
  /// [problem] says why the settings can't be used.
  final LaunchSettings? settings;

  /// The app's own arguments, with the driver's taken out.
  final List<String> appArgs;

  /// Why settings were given but can't be used.
  final String? problem;
}

/// What the runner puts after a web page's `#`: the run's settings, and the
/// fragment the page's address had before them, to put back.
final class FragmentLaunch {
  const FragmentLaunch({required this.values, required this.rest});

  /// `REHEARSE_…` names and their values, decoded.
  final Map<String, String> values;

  /// The fragment without them: `/sign-in` from `#/sign-in&REHEARSE_URL=…`.
  final String rest;
}

/// Reads the run's settings from a web page's fragment (`REHEARSE_URL=…&REHEARSE_TOKEN=…`),
/// as given, percent-encoded. They come there and not in the query, which the
/// page's server would see; and the browser is handed the address in a file, as
/// its arguments are listed for every user of the machine.
FragmentLaunch readFragment(String fragment) {
  final values = <String, String>{};
  final rest = <String>[];
  for (final part in fragment.split('&')) {
    final eq = part.indexOf('=');
    if (eq > 0 && part.startsWith('REHEARSE_')) {
      final raw = part.substring(eq + 1);
      String value;
      try {
        value = Uri.decodeComponent(raw);
      } on ArgumentError {
        value = raw;
      }
      values[part.substring(0, eq)] = value;
    } else if (part.isNotEmpty) {
      rest.add(part);
    }
  }
  return FragmentLaunch(values: values, rest: rest.join('&'));
}

/// Reads the settings from `NAME=value` arguments, else the environment.
/// None given means the app was started by hand: the driver stays off.
LaunchRead readLaunch(Map<String, String> environment, List<String> args) {
  final found = <String, String>{};
  final appArgs = <String>[];
  for (final a in args) {
    final eq = a.indexOf('=');
    final key = eq < 0 ? a : a.substring(0, eq);
    if (eq > 0 && LaunchNames.all.contains(key)) {
      found[key] = a.substring(eq + 1);
    } else {
      appArgs.add(a);
    }
  }
  for (final key in LaunchNames.all) {
    final v = environment[key];
    if (!found.containsKey(key) && v != null && v.isNotEmpty) found[key] = v;
  }
  appArgs.addAll(_listed(environment[LaunchNames.args]));
  if (found.isEmpty) return LaunchRead(appArgs: appArgs);

  final missing = LaunchNames.all.where((k) => (found[k] ?? '').isEmpty).toList();
  if (missing.isNotEmpty) {
    return LaunchRead(appArgs: appArgs, problem: '${missing.join(' and ')} not given, so the driver stays off');
  }
  final raw = found[LaunchNames.url]!;
  final url = Uri.tryParse(raw);
  if (url == null || (url.scheme != 'ws') || url.host.isEmpty || !url.hasPort) {
    return LaunchRead(appArgs: appArgs, problem: '${LaunchNames.url} must be ws://127.0.0.1:<port>/, not `$raw`');
  }
  if (!isLoopback(url.host) && !isUniqueLocalV6(url.host)) {
    return LaunchRead(
      appArgs: appArgs,
      problem:
          '${LaunchNames.url} names `${url.host}`; the driver dials only this machine (127.0.0.1), or on a real '
          'iPhone the Mac at the other end of its cable',
    );
  }
  return LaunchRead(
    appArgs: appArgs,
    settings: LaunchSettings(url: url, token: found[LaunchNames.token]!, name: found[LaunchNames.name]!),
  );
}

/// The arguments in a JSON list; none when there is no list.
List<String> _listed(String? json) {
  if (json == null || json.isEmpty) return const [];
  try {
    final list = jsonDecode(json);
    return [if (list is List) ...list.whereType<String>()];
  } on FormatException {
    return const [];
  }
}

/// Whether [host] is this machine.
/// Whether [host] is an address of a unique local IPv6 network (`fd00::/8`), as the network a
/// cable makes between a Mac and an iPhone is: written whole or in short, hex digits and colons.
bool isUniqueLocalV6(String host) {
  final h = host.toLowerCase().replaceAll('[', '').replaceAll(']', '');
  return h.startsWith('fd') && h.contains(':') && h.length <= 39 && RegExp(r'^[0-9a-f:]+$').hasMatch(h);
}

bool isLoopback(String host) {
  final h = host.toLowerCase();
  if (h == 'localhost' || h == '::1' || h == '[::1]') return true;
  final parts = h.split('.');
  bool octet(String p) {
    final n = int.tryParse(p);
    return n != null && n >= 0 && n <= 255;
  }

  return parts.length == 4 && parts[0] == '127' && parts.every(octet);
}
