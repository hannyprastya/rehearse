// The offline switch against real sockets on this machine. No widgets here:
// flutter_test's binding would mock HTTP, and this needs the real thing.

import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:rehearse_driver/src/network.dart';

void main() {
  late HttpServer server;
  late NetworkSwitch network;

  setUp(() async {
    server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
    server.listen((r) {
      r.response.write('ok');
      r.response.close();
    });
    network = NetworkSwitch();
  });

  tearDown(() => server.close(force: true));

  Uri at(String path) => Uri.parse('http://127.0.0.1:${server.port}$path');

  Future<String> get(Uri uri) async {
    final client = HttpClient();
    try {
      final response = await (await client.getUrl(uri)).close();
      return await response.transform(utf8.decoder).join();
    } finally {
      client.close(force: true);
    }
  }

  test('online, the app reaches the network as usual', () async {
    expect(await network.runGated(() => get(at('/'))), 'ok');
  });

  test('offline, HTTP fails as if unplugged, and works again when back online', () async {
    network.set(false);
    await expectLater(network.runGated(() => get(at('/'))), throwsA(isA<SocketException>()));
    network.set(true);
    expect(await network.runGated(() => get(at('/'))), 'ok');
  });

  test('offline, a raw socket fails too', () async {
    network.set(false);
    await expectLater(
      network.runGated(() => Socket.connect(InternetAddress.loopbackIPv4, server.port)),
      throwsA(isA<SocketException>().having((e) => e.message, 'message', contains('offline'))),
    );
  });

  test('offline, HTTPS fails too, though it opens its sockets by another path', () async {
    network.set(false);
    final client = network.runGated(HttpClient.new);
    addTearDown(() => client.close(force: true));
    await expectLater(
      network.runGated(() async => (await client.getUrl(Uri.parse('https://127.0.0.1:${server.port}/'))).close()),
      throwsA(isA<SocketException>().having((e) => e.message, 'message', contains('offline'))),
    );
  });

  test('going offline closes the sockets the app already has open', () async {
    final socket = await network.runGated(() => Socket.connect(InternetAddress.loopbackIPv4, server.port));
    final closed = Completer<void>();
    socket.listen((_) {}, onDone: closed.complete, onError: (Object _) => closed.complete());
    network.set(false);
    await closed.future.timeout(const Duration(seconds: 5));
  });

  test('outside the gates (the driver\'s own socket), nothing is refused', () async {
    network.set(false);
    expect(await get(at('/')), 'ok');
  });

  test('the app can listen for the network coming back', () {
    final heard = <bool>[];
    network.online.addListener(() => heard.add(network.isOnline));
    network
      ..set(false)
      ..set(false)
      ..set(true);
    expect(heard, [false, true]);
  });

  test('overrides the app installed before are still called', () async {
    final asked = <Uri>[];
    final theirs = _Recording(asked);
    await HttpOverrides.runWithHttpOverrides(() => network.runGated(() => get(at('/x'))), theirs);
    expect(asked, [at('/x')]);
  });
}

final class _Recording extends HttpOverrides {
  _Recording(this.asked);
  final List<Uri> asked;

  @override
  String findProxyFromEnvironment(Uri url, Map<String, String>? environment) {
    asked.add(url);
    return 'DIRECT';
  }
}
