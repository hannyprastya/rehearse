import 'dart:async';
import 'dart:ui' as ui;

import 'package:flutter/services.dart';

import 'protocol.dart' as p;

/// The run's settings as the driver's Android part read them from the
/// launching intent: `REHEARSE_URL`, `REHEARSE_TOKEN`, `REHEARSE_NAME`, and
/// the app's own arguments under `REHEARSE_ARGS`.
final class IntentSettings {
  const IntentSettings(this.values, this.args);
  final Map<String, String> values;
  final List<String> args;
}

const _channel = 'rehearse_driver';
const _codec = StandardMethodCodec();

/// Asks the driver's Android part for the settings in the intent that started
/// the app. Null when there are none, or no Android part answers.
///
/// It talks to the platform directly, not through a `MethodChannel`, because
/// it runs before the app's `main`, which may set up Flutter's binding its own
/// way: the driver must not set it up first.
Future<IntentSettings?> askAndroid({Duration limit = const Duration(seconds: 2)}) async {
  final reply = Completer<ByteData?>();
  ui.PlatformDispatcher.instance.sendPlatformMessage(
    _channel,
    _codec.encodeMethodCall(const MethodCall('launchSettings')),
    reply.complete,
  );
  final ByteData? data;
  try {
    data = await reply.future.timeout(limit);
  } on TimeoutException {
    return null;
  }
  if (data == null) return null; // no Android part: a build without the plugin
  final Object? result;
  try {
    result = _codec.decodeEnvelope(data);
  } on PlatformException {
    return null;
  }
  return parseIntentSettings(result);
}

/// The settings in the Android part's answer, if it has any.
IntentSettings? parseIntentSettings(Object? result) {
  if (result is! Map || result.isEmpty) return null;
  final values = <String, String>{
    for (final e in result.entries)
      if (e.key is String && e.value is String) e.key as String: e.value as String,
  };
  final args = result['REHEARSE_ARGS'];
  return IntentSettings(values, [if (args is List) ...args.whereType<String>()]);
}

/// Where the app's Flutter view starts on the screen, in its pixels, as the
/// driver's Android part measures it; null at the screen's corner, or when no
/// Android part answers.
Future<p.Point?> askViewOrigin({Duration limit = const Duration(milliseconds: 500)}) async {
  final reply = Completer<ByteData?>();
  ui.PlatformDispatcher.instance.sendPlatformMessage(
    _channel,
    _codec.encodeMethodCall(const MethodCall('viewOrigin')),
    reply.complete,
  );
  final Object? result;
  try {
    final data = await reply.future.timeout(limit);
    if (data == null) return null;
    result = _codec.decodeEnvelope(data);
  } on TimeoutException {
    return null;
  } on PlatformException {
    return null;
  }
  return parseViewOrigin(result);
}

/// The origin in the Android part's answer, `[x, y]`: null at the corner.
p.Point? parseViewOrigin(Object? result) {
  if (result is! List || result.length != 2) return null;
  final [x, y] = result;
  if (x is! num || y is! num || (x == 0 && y == 0)) return null;
  return p.Point(x.toDouble(), y.toDouble());
}
