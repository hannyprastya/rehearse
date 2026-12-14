import 'dart:convert';
import 'dart:ffi';

/// An environment variable of this process, read through C's `getenv`: on
/// iOS, Dart's `Platform.environment` is always empty.
String? iosVariable(String name) {
  final c = DynamicLibrary.process();
  final malloc = c.lookupFunction<Pointer<Uint8> Function(Size), Pointer<Uint8> Function(int)>('malloc');
  final free = c.lookupFunction<Void Function(Pointer<Uint8>), void Function(Pointer<Uint8>)>('free');
  final getenv = c.lookupFunction<Pointer<Uint8> Function(Pointer<Uint8>), Pointer<Uint8> Function(Pointer<Uint8>)>(
    'getenv',
  );

  final bytes = utf8.encode(name);
  final asked = malloc(bytes.length + 1);
  if (asked == nullptr) return null;
  for (var i = 0; i < bytes.length; i++) {
    asked[i] = bytes[i];
  }
  asked[bytes.length] = 0;
  final found = getenv(asked);
  free(asked);
  if (found == nullptr) return null;
  var length = 0;
  while (found[length] != 0) {
    length++;
  }
  return utf8.decode(found.asTypedList(length), allowMalformed: true);
}
