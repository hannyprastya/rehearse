// What the manager's app and staff's share: their words, and the server.

import 'dart:convert';
import 'dart:io';

import 'package:flutter/services.dart';

/// The apps' words, by key (`team.request.approved`), from lib/l10n/en.json.
class Texts {
  Texts(this._json);
  final Map<String, dynamic> _json;

  static Future<Texts> load() async =>
      Texts(jsonDecode(await rootBundle.loadString('lib/l10n/en.json')) as Map<String, dynamic>);

  String call(String key, [Map<String, Object> values = const {}]) {
    Object? v = _json;
    for (final part in key.split('.')) {
      v = v is Map<String, dynamic> ? v[part] : null;
    }
    var text = v is String ? v : key;
    values.forEach((k, value) => text = text.replaceAll('{$k}', '$value'));
    return text;
  }
}

/// The team's server: `--server=http://localhost:8081`, which on a phone
/// `adb reverse` carries to this computer.
class Server {
  Server(List<String> args)
    : base = Uri.parse(
        args.where((a) => a.startsWith('--server=')).map((a) => a.substring(9)).firstOrNull ?? 'http://localhost:8081',
      );
  final Uri base;

  Future<Map<String, dynamic>> call(String method, String path, [Object? body]) async {
    final client = HttpClient()..connectionTimeout = const Duration(seconds: 3);
    try {
      final req = await client.openUrl(method, base.resolve(path));
      req.headers.contentType = ContentType.json;
      if (body != null) req.write(jsonEncode(body));
      final res = await req.close().timeout(const Duration(seconds: 5));
      final text = await utf8.decoder.bind(res).join();
      if (res.statusCode >= 300) throw HttpException('${res.statusCode}: $text');
      return jsonDecode(text) as Map<String, dynamic>;
    } finally {
      client.close(force: true);
    }
  }
}
