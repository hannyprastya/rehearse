// The shop's server: products, a manager who signs in, and the sales the
// till sends. Small on purpose: what Rehearse's flows need to check a sale
// reached it, and nothing else. Its data is a JSON file beside it.
//
//   server --reset --seed demo   writes the demo data, with no sales, and exits
//   server [--port 8080]         serves it
//
// GET  /health                    ok
// GET  /api/products              the products
// POST /api/sales                 a sale from the till: { items: [id…], discount }
// POST /api/login                 { user, password } → { token }
// GET  /api/sales?latest=N        the last N sales, newest first (a manager's token)

import 'dart:convert';
import 'dart:io';
import 'dart:math';

final File db = File('${File(Platform.script.toFilePath()).parent.path}/shop.json');

const demo = {
  'products': [
    {'id': 'beans', 'name': 'Coffee beans 250 g', 'price': 950},
    {'id': 'tea', 'name': 'Tea bags 25 pcs', 'price': 420},
    {'id': 'milk', 'name': 'Oat milk 1 l', 'price': 260},
  ],
  'users': [
    {'user': 'manager', 'password': 'manager-demo', 'pin': '5678'},
  ],
  'sales': <Object>[],
};

Map<String, dynamic> load() => db.existsSync()
    ? jsonDecode(db.readAsStringSync()) as Map<String, dynamic>
    : jsonDecode(jsonEncode(demo)) as Map<String, dynamic>;

void save(Map<String, dynamic> data) => db.writeAsStringSync(const JsonEncoder.withIndent('  ').convert(data));

Future<void> main(List<String> args) async {
  if (args.contains('--reset')) {
    save(jsonDecode(jsonEncode(demo)) as Map<String, dynamic>);
    stdout.writeln('reset: ${db.path}');
    return;
  }
  final at = args.indexOf('--port');
  final port = at >= 0 && at + 1 < args.length ? int.parse(args[at + 1]) : 8080;
  final tokens = <String>{};
  final random = Random.secure();
  final server = await HttpServer.bind(InternetAddress.loopbackIPv4, port);
  stdout.writeln('serving on http://localhost:$port');

  await for (final req in server) {
    final res = req.response..headers.contentType = ContentType.json;
    void send(int status, Object body) => res
      ..statusCode = status
      ..write(jsonEncode(body))
      ..close();
    try {
      final data = load();
      final path = req.uri.path;
      final body = req.method == 'POST' ? jsonDecode(await utf8.decoder.bind(req).join()) : null;
      if (path == '/health') {
        send(200, {'ok': true});
      } else if (path == '/api/products' && req.method == 'GET') {
        send(200, {'items': data['products']});
      } else if (path == '/api/login' && req.method == 'POST') {
        final users = (data['users'] as List).cast<Map<String, dynamic>>();
        final ok = users.any((u) => u['user'] == body['user'] && u['password'] == body['password']);
        if (!ok) {
          send(401, {'error': 'wrong user or password'});
          continue;
        }
        final token = List.generate(16, (_) => random.nextInt(16).toRadixString(16)).join();
        tokens.add(token);
        send(200, {'token': token});
      } else if (path == '/api/sales' && req.method == 'POST') {
        final products = {for (final p in (data['products'] as List).cast<Map<String, dynamic>>()) p['id']: p};
        final items = (body['items'] as List).cast<String>();
        if (items.isEmpty || items.any((i) => !products.containsKey(i))) {
          send(400, {'error': 'a sale holds known products'});
          continue;
        }
        final discount = (body['discount'] as num?)?.toInt() ?? 0;
        final subtotal = items.fold<int>(0, (s, i) => s + (products[i]!['price'] as int));
        final sale = {
          'id': (data['sales'] as List).length + 1,
          'items': items,
          'discount': discount,
          'total': subtotal * (100 - discount) ~/ 100,
          'at': DateTime.now().toUtc().toIso8601String(),
        };
        (data['sales'] as List).add(sale);
        save(data);
        send(201, sale);
      } else if (path == '/api/sales' && req.method == 'GET') {
        final auth = req.headers.value('authorization') ?? '';
        if (!tokens.contains(auth.replaceFirst('Bearer ', ''))) {
          send(401, {'error': 'sign in as the manager'});
          continue;
        }
        final latest = int.tryParse(req.uri.queryParameters['latest'] ?? '') ?? 20;
        final sales = (data['sales'] as List).reversed.take(latest).toList();
        send(200, {'items': sales});
      } else {
        send(404, {'error': 'no such path'});
      }
    } catch (e) {
      send(400, {'error': '$e'});
    }
  }
}
