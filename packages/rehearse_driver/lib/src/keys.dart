import 'package:flutter/services.dart';

/// One key, with the physical key a keyboard would send for it.
final class KeyPair {
  const KeyPair(this.logical, this.physical, [this.character]);
  final LogicalKeyboardKey logical;
  final PhysicalKeyboardKey physical;

  /// What it types, for a key that types something.
  final String? character;
}

/// A key or shortcut as a flow writes it: `enter`, `tab`, `ctrl+s`,
/// `shift+tab`, `alt+f4`. Modifiers first, then one key.
final class Chord {
  const Chord(this.modifiers, this.key);
  final List<KeyPair> modifiers;
  final KeyPair key;

  /// Whether it is Enter alone: on a text field, that submits it.
  bool get isPlainEnter => modifiers.isEmpty && key.logical == LogicalKeyboardKey.enter;

  static Chord parse(String text) {
    final parts = text.split('+').map((p) => p.trim().toLowerCase()).toList();
    if (parts.any((p) => p.isEmpty)) throw FormatException('`$text` is not a key: write it as `ctrl+s`');
    final mods = <KeyPair>[];
    for (final m in parts.sublist(0, parts.length - 1)) {
      mods.add(_modifiers[m] ?? (throw FormatException('`$m` in `$text` is not a modifier: ctrl, shift, alt or meta')));
    }
    final name = parts.last;
    final key = keyNamed(name, typing: mods.every((m) => m.logical == LogicalKeyboardKey.shiftLeft));
    if (key == null) throw FormatException('`$name` is not a key Rehearse knows');
    return Chord(mods, key);
  }
}

final Map<String, KeyPair> _modifiers = {
  'ctrl': const KeyPair(LogicalKeyboardKey.controlLeft, PhysicalKeyboardKey.controlLeft),
  'control': const KeyPair(LogicalKeyboardKey.controlLeft, PhysicalKeyboardKey.controlLeft),
  'shift': const KeyPair(LogicalKeyboardKey.shiftLeft, PhysicalKeyboardKey.shiftLeft),
  'alt': const KeyPair(LogicalKeyboardKey.altLeft, PhysicalKeyboardKey.altLeft),
  'option': const KeyPair(LogicalKeyboardKey.altLeft, PhysicalKeyboardKey.altLeft),
  'meta': const KeyPair(LogicalKeyboardKey.metaLeft, PhysicalKeyboardKey.metaLeft),
  'cmd': const KeyPair(LogicalKeyboardKey.metaLeft, PhysicalKeyboardKey.metaLeft),
  'win': const KeyPair(LogicalKeyboardKey.metaLeft, PhysicalKeyboardKey.metaLeft),
};

final Map<String, KeyPair> _named = {
  'enter': const KeyPair(LogicalKeyboardKey.enter, PhysicalKeyboardKey.enter),
  'return': const KeyPair(LogicalKeyboardKey.enter, PhysicalKeyboardKey.enter),
  'tab': const KeyPair(LogicalKeyboardKey.tab, PhysicalKeyboardKey.tab),
  'escape': const KeyPair(LogicalKeyboardKey.escape, PhysicalKeyboardKey.escape),
  'esc': const KeyPair(LogicalKeyboardKey.escape, PhysicalKeyboardKey.escape),
  'space': const KeyPair(LogicalKeyboardKey.space, PhysicalKeyboardKey.space, ' '),
  'backspace': const KeyPair(LogicalKeyboardKey.backspace, PhysicalKeyboardKey.backspace),
  'delete': const KeyPair(LogicalKeyboardKey.delete, PhysicalKeyboardKey.delete),
  'up': const KeyPair(LogicalKeyboardKey.arrowUp, PhysicalKeyboardKey.arrowUp),
  'down': const KeyPair(LogicalKeyboardKey.arrowDown, PhysicalKeyboardKey.arrowDown),
  'left': const KeyPair(LogicalKeyboardKey.arrowLeft, PhysicalKeyboardKey.arrowLeft),
  'right': const KeyPair(LogicalKeyboardKey.arrowRight, PhysicalKeyboardKey.arrowRight),
  'home': const KeyPair(LogicalKeyboardKey.home, PhysicalKeyboardKey.home),
  'end': const KeyPair(LogicalKeyboardKey.end, PhysicalKeyboardKey.end),
  'pageup': const KeyPair(LogicalKeyboardKey.pageUp, PhysicalKeyboardKey.pageUp),
  'pagedown': const KeyPair(LogicalKeyboardKey.pageDown, PhysicalKeyboardKey.pageDown),
  'f1': const KeyPair(LogicalKeyboardKey.f1, PhysicalKeyboardKey.f1),
  'f2': const KeyPair(LogicalKeyboardKey.f2, PhysicalKeyboardKey.f2),
  'f3': const KeyPair(LogicalKeyboardKey.f3, PhysicalKeyboardKey.f3),
  'f4': const KeyPair(LogicalKeyboardKey.f4, PhysicalKeyboardKey.f4),
  'f5': const KeyPair(LogicalKeyboardKey.f5, PhysicalKeyboardKey.f5),
  'f6': const KeyPair(LogicalKeyboardKey.f6, PhysicalKeyboardKey.f6),
  'f7': const KeyPair(LogicalKeyboardKey.f7, PhysicalKeyboardKey.f7),
  'f8': const KeyPair(LogicalKeyboardKey.f8, PhysicalKeyboardKey.f8),
  'f9': const KeyPair(LogicalKeyboardKey.f9, PhysicalKeyboardKey.f9),
  'f10': const KeyPair(LogicalKeyboardKey.f10, PhysicalKeyboardKey.f10),
  'f11': const KeyPair(LogicalKeyboardKey.f11, PhysicalKeyboardKey.f11),
  'f12': const KeyPair(LogicalKeyboardKey.f12, PhysicalKeyboardKey.f12),
};

const _letters = [
  PhysicalKeyboardKey.keyA, PhysicalKeyboardKey.keyB, PhysicalKeyboardKey.keyC, PhysicalKeyboardKey.keyD, //
  PhysicalKeyboardKey.keyE, PhysicalKeyboardKey.keyF, PhysicalKeyboardKey.keyG, PhysicalKeyboardKey.keyH,
  PhysicalKeyboardKey.keyI, PhysicalKeyboardKey.keyJ, PhysicalKeyboardKey.keyK, PhysicalKeyboardKey.keyL,
  PhysicalKeyboardKey.keyM, PhysicalKeyboardKey.keyN, PhysicalKeyboardKey.keyO, PhysicalKeyboardKey.keyP,
  PhysicalKeyboardKey.keyQ, PhysicalKeyboardKey.keyR, PhysicalKeyboardKey.keyS, PhysicalKeyboardKey.keyT,
  PhysicalKeyboardKey.keyU, PhysicalKeyboardKey.keyV, PhysicalKeyboardKey.keyW, PhysicalKeyboardKey.keyX,
  PhysicalKeyboardKey.keyY, PhysicalKeyboardKey.keyZ,
];

const _digits = [
  PhysicalKeyboardKey.digit0, PhysicalKeyboardKey.digit1, PhysicalKeyboardKey.digit2, PhysicalKeyboardKey.digit3, //
  PhysicalKeyboardKey.digit4, PhysicalKeyboardKey.digit5, PhysicalKeyboardKey.digit6, PhysicalKeyboardKey.digit7,
  PhysicalKeyboardKey.digit8, PhysicalKeyboardKey.digit9,
];

/// The key a name stands for: a named key, a letter or a digit. [typing]
/// says whether it types its character (no modifier but shift is held).
KeyPair? keyNamed(String name, {bool typing = true}) {
  final named = _named[name];
  if (named != null) return named;
  if (name.length != 1) return null;
  final c = name.codeUnitAt(0);
  if (c >= 0x61 && c <= 0x7a) {
    return KeyPair(LogicalKeyboardKey(c), _letters[c - 0x61], typing ? name : null);
  }
  if (c >= 0x30 && c <= 0x39) {
    return KeyPair(LogicalKeyboardKey(c), _digits[c - 0x30], typing ? name : null);
  }
  return null;
}
