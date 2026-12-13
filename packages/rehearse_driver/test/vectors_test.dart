// Every example in crates/rehearse-protocol/vectors/ reads and writes back
// to the same JSON here, as it does in the Rust crates.

import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:rehearse_driver/src/protocol.dart' as p;

/// Whether two decoded JSON values are the same, key order aside.
bool same(Object? a, Object? b) {
  if (a is num && b is num) return a == b;
  if (a is List && b is List) {
    if (a.length != b.length) return false;
    for (var i = 0; i < a.length; i++) {
      if (!same(a[i], b[i])) return false;
    }
    return true;
  }
  if (a is Map && b is Map) {
    if (a.length != b.length) return false;
    return a.keys.every((k) => b.containsKey(k) && same(a[k], b[k]));
  }
  return a == b;
}

Object? roundTrip(String type, Object? json) => switch (type) {
  'hello' => p.Hello.fromJson(json).toJson(),
  'tree' => p.Tree.fromJson(json).toJson(),
  'action' => p.Action.fromJson(json).toJson(),
  'event' => p.DriverEvent.fromJson(json).toJson(),
  'settled' => p.Settled.fromJson(json).toJson(),
  'rpc' => p.RpcMessage.fromJson(json).toJson(),
  _ => throw StateError('no reader for `$type`'),
};

void main() {
  final dir = Directory('../../crates/rehearse-protocol/vectors');
  final files = dir.listSync().whereType<File>().where((f) => f.path.endsWith('.json')).toList()
    ..sort((a, b) => a.path.compareTo(b.path));

  test('the vectors are there', () {
    expect(files.length, greaterThanOrEqualTo(15), reason: 'looked in ${dir.absolute.path}');
  });

  for (final file in files) {
    final vector = jsonDecode(file.readAsStringSync()) as Map<String, Object?>;
    test('${file.uri.pathSegments.last}: ${vector['about']}', () {
      final json = vector['json'];
      final back = jsonDecode(jsonEncode(roundTrip(vector['type']! as String, json)));
      expect(same(back, json), isTrue, reason: 'read and written back:\n$back\nexpected:\n$json');
    });
  }

  test('a field the driver does not know is ignored, never refused', () {
    final tree = p.Tree.fromJson({
      'settled': true,
      'future': 1,
      'elements': [
        {
          'node': 1,
          'rect': {'x': 0, 'y': 0, 'width': 1, 'height': 1},
          'colour': 'red',
        },
      ],
    });
    expect(tree.elements.single.node, 1);
  });

  test('a malformed action is a FormatException, which the driver answers as bad parameters', () {
    expect(() => p.Action.fromJson({'action': 'tap', 'node': 'three'}), throwsFormatException);
    expect(() => p.Action.fromJson({'action': 'fly'}), throwsFormatException);
    expect(() => p.Action.fromJson({'action': 'scroll', 'direction': 'sideways'}), throwsFormatException);
    expect(() => p.Action.fromJson('tap'), throwsFormatException);
  });

  test('every action the protocol names can be read', () {
    expect(p.Action.names, hasLength(12));
  });
}
