// The driver's end of the socket, against a stand-in runner on this machine.

import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:rehearse_driver/src/connection.dart';
import 'package:rehearse_driver/src/errors.dart';
import 'package:rehearse_driver/src/protocol.dart' as p;

/// A runner: takes one connection and hands out what it receives.
final class Runner {
  Runner._(this._server);
  final HttpServer _server;
  final Completer<WebSocket> _socket = Completer();
  final Completer<Uri> _asked = Completer();
  final StreamController<Object> _in = StreamController();
  late final StreamIterator<Object> _received = StreamIterator(_in.stream);

  static Future<Runner> start() async {
    final r = Runner._(await HttpServer.bind(InternetAddress.loopbackIPv4, 0));
    r._server.listen((req) async {
      r._asked.complete(req.uri);
      final ws = await WebSocketTransformer.upgrade(req);
      ws.listen((Object? m) => r._in.add(m!));
      r._socket.complete(ws);
    });
    return r;
  }

  Uri get url => Uri.parse('ws://127.0.0.1:${_server.port}/?token=t&name=app');

  Future<void> call(int id, String method, [Object? params]) async {
    (await _socket.future).add(jsonEncode({'jsonrpc': '2.0', 'id': id, 'method': method, 'params': ?params}));
  }

  /// The next message: a decoded JSON map, or the bytes of a binary frame.
  Future<Object> next() async {
    if (!await _received.moveNext().timeout(const Duration(seconds: 5))) throw StateError('closed');
    final m = _received.current;
    return m is String ? jsonDecode(m) as Object : m;
  }

  Future<void> close() async {
    if (_socket.isCompleted) await (await _socket.future).close();
    await _server.close(force: true);
  }
}

void main() {
  late Runner runner;
  late Connection connection;
  final release = Completer<void>();

  setUp(() async {
    runner = await Runner.start();
    connection = await Connection.open(runner.url);
    unawaited(
      connection.serve((method, params, id) async {
        switch (method) {
          case 'ping':
            return {};
          case 'echo':
            return params;
          case 'logThenAnswer':
            connection.notify(const p.Log('info', 'during'));
            connection.notify(const p.Changed());
            return {'done': true};
          case 'picture':
            connection.picture(id, Uint8List.fromList([137, 80, 78, 71]));
            return {'bytes': 4};
          case 'stale':
            throw const DriverException(p.ErrorCodes.staleRef, 'node 3 is no longer on screen');
          case 'bad':
            throw const FormatException('`node` has the wrong type');
          case 'broken':
            throw StateError('oops');
          case 'slow':
            await release.future;
            return {'slow': true};
          default:
            throw UnknownMethod(method);
        }
      }),
    );
  });

  tearDown(() => runner.close());

  test('the token and the name travel in the address it opens', () async {
    final asked = await runner._asked.future;
    expect(asked.queryParameters, {'token': 't', 'name': 'app'});
  });

  test('an answer carries the request\'s id', () async {
    await runner.call(1, 'echo', {'a': 1});
    expect(await runner.next(), {
      'jsonrpc': '2.0',
      'id': 1,
      'result': {'a': 1},
    });
  });

  test('what a call causes is told before its answer', () async {
    await runner.call(2, 'logThenAnswer');
    expect((await runner.next() as Map)['method'], 'log');
    expect((await runner.next() as Map)['method'], 'changed');
    expect((await runner.next() as Map)['id'], 2);
  });

  test('a picture comes as a binary frame, the id in 8 bytes, before the answer', () async {
    await runner.call(258, 'picture');
    final frame = await runner.next() as List<int>;
    expect(frame.sublist(0, 8), [0, 0, 0, 0, 0, 0, 1, 2]);
    expect(frame.sublist(8), [137, 80, 78, 71]);
    expect(await runner.next(), {
      'jsonrpc': '2.0',
      'id': 258,
      'result': {'bytes': 4},
    });
  });

  test('errors carry Rehearse\'s code, or JSON-RPC\'s own number', () async {
    await runner.call(3, 'stale');
    expect((await runner.next() as Map)['error'], {
      'code': -32000,
      'message': 'node 3 is no longer on screen',
      'data': {'code': 'stale_ref'},
    });
    await runner.call(4, 'bad');
    expect(((await runner.next() as Map)['error'] as Map)['code'], -32602);
    await runner.call(5, 'fly');
    expect(((await runner.next() as Map)['error'] as Map)['code'], -32601);
    await runner.call(6, 'broken');
    final broken = (await runner.next() as Map)['error'] as Map;
    expect(broken['data'], {'code': 'internal'});
    expect(broken['message'], contains('oops'));
  });

  test('a ping is answered while a slow call waits', () async {
    await runner.call(7, 'slow');
    await runner.call(8, 'ping');
    expect((await runner.next() as Map)['id'], 8);
    release.complete();
    expect((await runner.next() as Map)['id'], 7);
  });

  test('what is not a request is not answered', () async {
    final ws = await runner._socket.future;
    ws.add('not json');
    ws.add(jsonEncode({'jsonrpc': '2.0', 'method': 'changed'}));
    await runner.call(9, 'ping');
    expect((await runner.next() as Map)['id'], 9);
  });
}
