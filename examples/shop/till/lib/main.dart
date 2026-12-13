// A shop's till: a clerk signs in, sells products, a manager approves a
// discount with their PIN, and each sale goes to the shop's server. Offline,
// sales wait on the till and go as soon as the server can be reached again.
//
//   till --server=http://localhost:8080

import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';

/// The clerk's PIN, and the manager's for a discount, as the server's demo data has them.
const clerkPin = '1234';
const managerPin = '5678';

Future<void> main(List<String> args) async {
  WidgetsFlutterBinding.ensureInitialized();
  final given = args.where((a) => a.startsWith('--server=')).map((a) => a.substring(9));
  final server = Uri.parse(given.isEmpty ? 'http://localhost:8080' : given.first);
  final texts = Texts(jsonDecode(await rootBundle.loadString('lib/l10n/en.json')) as Map<String, dynamic>);
  runApp(TillApp(server: server, texts: texts));
}

/// The till's words, by key (`till.sale.paid`), from lib/l10n/en.json.
class Texts {
  Texts(this._json);
  final Map<String, dynamic> _json;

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

class TillApp extends StatefulWidget {
  const TillApp({super.key, required this.server, required this.texts});
  final Uri server;
  final Texts texts;

  @override
  State<TillApp> createState() => _TillAppState();
}

class _TillAppState extends State<TillApp> {
  bool signedIn = false;

  @override
  Widget build(BuildContext context) => MaterialApp(
    title: widget.texts('till.title'),
    theme: ThemeData(colorSchemeSeed: Colors.brown),
    home: signedIn
        ? TillPage(server: widget.server, t: widget.texts)
        : SignInPage(t: widget.texts, onSignedIn: () => setState(() => signedIn = true)),
  );
}

class SignInPage extends StatefulWidget {
  const SignInPage({super.key, required this.t, required this.onSignedIn});
  final Texts t;
  final VoidCallback onSignedIn;

  @override
  State<SignInPage> createState() => _SignInPageState();
}

class _SignInPageState extends State<SignInPage> {
  final pin = TextEditingController();
  bool wrong = false;

  void signIn() {
    if (pin.text == clerkPin) {
      widget.onSignedIn();
    } else {
      setState(() => wrong = true);
    }
  }

  @override
  Widget build(BuildContext context) {
    final t = widget.t;
    return Scaffold(
      body: Center(
        child: SizedBox(
          width: 320,
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              Semantics(
                identifier: 'pin',
                child: TextField(
                  controller: pin,
                  obscureText: true,
                  keyboardType: TextInputType.number,
                  decoration: InputDecoration(labelText: t('till.pin')),
                  onSubmitted: (_) => signIn(),
                ),
              ),
              const SizedBox(height: 16),
              FilledButton(onPressed: signIn, child: Text(t('till.signIn'))),
              if (wrong) Text(t('till.wrongPin'), style: const TextStyle(color: Colors.red)),
            ],
          ),
        ),
      ),
    );
  }
}

class Product {
  Product(this.id, this.name, this.price);
  final String id;
  final String name;
  final int price;
}

class TillPage extends StatefulWidget {
  const TillPage({super.key, required this.server, required this.t});
  final Uri server;
  final Texts t;

  @override
  State<TillPage> createState() => _TillPageState();
}

class _TillPageState extends State<TillPage> {
  List<Product> products = [];
  final List<Product> cart = [];
  bool discount = false;
  bool paid = false;

  /// Sales not yet on the server, oldest first.
  final List<Map<String, Object>> waiting = [];
  Timer? syncing;
  String? problem;

  @override
  void initState() {
    super.initState();
    loadProducts();
    // Sales wait while the server can't be reached, and go when it can.
    syncing = Timer.periodic(const Duration(seconds: 2), (_) => sync());
  }

  @override
  void dispose() {
    syncing?.cancel();
    super.dispose();
  }

  Future<Object?> call(String method, String path, [Object? body]) async {
    final client = HttpClient()..connectionTimeout = const Duration(seconds: 3);
    try {
      final req = await client.openUrl(method, widget.server.resolve(path));
      req.headers.contentType = ContentType.json;
      if (body != null) req.write(jsonEncode(body));
      final res = await req.close().timeout(const Duration(seconds: 5));
      final text = await utf8.decoder.bind(res).join();
      if (res.statusCode >= 300) throw HttpException('${res.statusCode}: $text');
      return jsonDecode(text);
    } finally {
      client.close(force: true);
    }
  }

  Future<void> loadProducts() async {
    try {
      final got = await call('GET', '/api/products') as Map<String, dynamic>;
      final items = (got['items'] as List).cast<Map<String, dynamic>>();
      setState(() {
        products = [for (final p in items) Product(p['id'] as String, p['name'] as String, p['price'] as int)];
        problem = null;
      });
    } catch (e) {
      setState(() => problem = '$e');
      Future<void>.delayed(const Duration(seconds: 2), loadProducts);
    }
  }

  Future<void> sync() async {
    while (waiting.isNotEmpty) {
      try {
        await call('POST', '/api/sales', waiting.first);
      } catch (_) {
        return;
      }
      if (!mounted) return;
      setState(() => waiting.removeAt(0));
    }
  }

  void pay() {
    if (cart.isEmpty) return;
    setState(() {
      waiting.add({
        'items': [for (final p in cart) p.id],
        'discount': discount ? 10 : 0,
      });
      cart.clear();
      discount = false;
      paid = true;
    });
    sync();
  }

  Future<void> askDiscount() async {
    final t = widget.t;
    final pin = TextEditingController();
    final approved = await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        title: Text(t('till.discount.apply')),
        content: Semantics(
          identifier: 'managerPin',
          child: TextField(
            controller: pin,
            obscureText: true,
            keyboardType: TextInputType.number,
            decoration: InputDecoration(labelText: t('till.discount.managerPin')),
          ),
        ),
        actions: [
          Semantics(
            identifier: 'approveDiscount',
            child: FilledButton(
              onPressed: () => Navigator.pop(context, pin.text == managerPin),
              child: Text(t('till.discount.approve')),
            ),
          ),
        ],
      ),
    );
    if (approved == true) setState(() => discount = true);
  }

  String money(int cents) => '${cents ~/ 100}.${(cents % 100).toString().padLeft(2, '0')}';

  @override
  Widget build(BuildContext context) {
    final t = widget.t;
    final subtotal = cart.fold<int>(0, (s, p) => s + p.price);
    final total = discount ? subtotal * 90 ~/ 100 : subtotal;
    return Scaffold(
      appBar: AppBar(title: Text(t('till.title'))),
      body: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Expanded(
            child: Wrap(
              spacing: 12,
              runSpacing: 12,
              children: [
                for (final p in products)
                  OutlinedButton(
                    onPressed: () => setState(() {
                      cart.add(p);
                      paid = false;
                    }),
                    child: Text(p.name),
                  ),
                if (problem != null) Text(problem!, style: const TextStyle(color: Colors.red)),
              ],
            ),
          ),
          SizedBox(
            width: 280,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                if (cart.isEmpty && !paid) Text(t('till.empty')),
                for (final p in cart) Text('${p.name}  ${money(p.price)}'),
                if (discount) Semantics(identifier: 'discount', child: Text(t('till.discount.applied'))),
                Semantics(identifier: 'total', child: Text(t('till.total', {'amount': money(total)}))),
                const SizedBox(height: 12),
                OutlinedButton(onPressed: cart.isEmpty ? null : askDiscount, child: Text(t('till.discount.apply'))),
                Semantics(
                  identifier: 'pay',
                  child: FilledButton(onPressed: cart.isEmpty ? null : pay, child: Text(t('till.pay'))),
                ),
                if (paid) Semantics(identifier: 'paid', child: Text(t('till.sale.paid'))),
                Semantics(
                  identifier: 'sync',
                  child: Text(
                    waiting.isEmpty ? t('till.sale.synced') : t('till.sale.waiting', {'count': waiting.length}),
                  ),
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}
