import 'dart:convert';
import 'dart:ffi';

/// `NSActivityUserInitiatedAllowingIdleSystemSleep`: work a person asked for,
/// though the machine may still go to sleep by itself.
const int _userInitiated = 0x00EFFFFF;

/// Asks macOS not to put this app to sleep behind other windows (App Nap).
/// Napping, it runs so slowly that a picture of its screen takes many seconds,
/// and an app in a test is often behind the window its tester looks at.
///
/// It holds for as long as the process runs. It is a courtesy of the system's:
/// when it can't be asked, the app runs as it would have.
void stayAwakeOnMacOS() {
  try {
    final lib = DynamicLibrary.process();
    final malloc = lib.lookupFunction<Pointer<Uint8> Function(Size), Pointer<Uint8> Function(int)>('malloc');
    final free = lib.lookupFunction<Void Function(Pointer<Uint8>), void Function(Pointer<Uint8>)>('free');
    final classNamed = lib
        .lookupFunction<Pointer<Void> Function(Pointer<Uint8>), Pointer<Void> Function(Pointer<Uint8>)>(
          'objc_getClass',
        );
    final selector = lib.lookupFunction<Pointer<Void> Function(Pointer<Uint8>), Pointer<Void> Function(Pointer<Uint8>)>(
      'sel_registerName',
    );
    // One entry point, `objc_msgSend`, looked up once for each shape of call.
    final send = lib
        .lookupFunction<
          Pointer<Void> Function(Pointer<Void>, Pointer<Void>),
          Pointer<Void> Function(Pointer<Void>, Pointer<Void>)
        >('objc_msgSend');
    final sendText = lib
        .lookupFunction<
          Pointer<Void> Function(Pointer<Void>, Pointer<Void>, Pointer<Uint8>),
          Pointer<Void> Function(Pointer<Void>, Pointer<Void>, Pointer<Uint8>)
        >('objc_msgSend');
    final sendActivity = lib
        .lookupFunction<
          Pointer<Void> Function(Pointer<Void>, Pointer<Void>, Uint64, Pointer<Void>),
          Pointer<Void> Function(Pointer<Void>, Pointer<Void>, int, Pointer<Void>)
        >('objc_msgSend');

    T withText<T>(String text, T Function(Pointer<Uint8>) use) {
      final bytes = utf8.encode(text);
      final p = malloc(bytes.length + 1);
      p.asTypedList(bytes.length).setAll(0, bytes);
      p[bytes.length] = 0;
      try {
        return use(p);
      } finally {
        free(p);
      }
    }

    Pointer<Void> sel(String name) => withText(name, selector);
    Pointer<Void> cls(String name) => withText(name, classNamed);

    final process = send(cls('NSProcessInfo'), sel('processInfo'));
    final why = withText(
      'A test is driving this app',
      (p) => sendText(cls('NSString'), sel('stringWithUTF8String:'), p),
    );
    if (process == nullptr || why == nullptr) return;
    final activity = sendActivity(process, sel('beginActivityWithOptions:reason:'), _userInitiated, why);
    // Kept: the activity ends when its token is let go.
    if (activity != nullptr) send(activity, sel('retain'));
  } on Object {
    // As it would have run without asking.
  }
}
