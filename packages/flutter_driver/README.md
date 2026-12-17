# rehearse_driver

Lets [Rehearse](../../README.md) drive a Flutter app through flows written in YAML. It goes into the app's test build only, from an entry point of its own, so release builds never carry it.

In the Rehearse repository it lives in `packages/flutter_driver/`, as the driver that goes inside a Flutter app. It is not Flutter's own `flutter_driver` package, and needs nothing from it.

## Use

Add it to the app. Until it is on pub.dev, take it from the release your `rehearse` is:

```yaml
dependencies:
  rehearse_driver:
    git:
      url: https://github.com/hannyprastya/rehearse
      ref: v1.0.0
      path: packages/flutter_driver
```

Or point at a clone of this repo: `path: ../rehearse/packages/flutter_driver`.

Give the test build its own entry, beside `main.dart`:

```dart
// lib/main_rehearse.dart
import 'package:rehearse_driver/rehearse_driver.dart';

import 'main.dart' as app;

void main(List<String> args) => RehearseDriver.run(app.main, args: args);
```

Build from it, and point a flow at the build:

```sh
flutter build windows -t lib/main_rehearse.dart   # or linux, macos, apk; or web, which runs in headless Chrome
```

```yaml
# flows/sign-in.yaml
name: sign in
app:
  windows: build/windows/x64/runner/Release/my_app.exe
steps:
  - setText: { id: pin, to: "1234" }
  - tap: { id: signIn }
  - see: { text: Welcome back }
```

```sh
rehearse test
```

On Android, build an APK from the same entry and name the app's package:

```sh
flutter build apk --release -t lib/main_rehearse.dart
```

```yaml
app:
  android: { apk: build/app/outputs/flutter-apk/app-release.apk, package: com.example.my_app }
```

On a booted iOS simulator, a debug build, the only kind Flutter makes for one; the driver needs nothing native there:

```sh
flutter build ios --simulator --debug --target lib/main_rehearse.dart
```

```yaml
app:
  ios: { app: build/ios/iphonesimulator/Runner.app, bundle: com.example.myApp }
```

`rehearse` empties the simulator's whole keychain before each flow, other apps' part of it too: use a simulator of its own, or `keepState: true`.

On Android, a release build opens sockets only with `<uses-permission android:name="android.permission.INTERNET"/>` in `android/app/src/main/AndroidManifest.xml`; Flutter's template puts it only in the debug manifest. `rehearse` installs the APK, starts it, and carries the run's settings to it in the launching intent, which the driver's small Android part reads. Use a test device or an emulator: any app on the device can start a test build, and the device must be unlocked.

What Android shows over the app (a permission dialog, the prompt for the device's PIN) is outside the driver's sight; `system:` steps answer it, as [the example's Android flows](example/flows/android) do, and `permissions:` in the app's block answers permissions before it starts.

Give the elements a flow needs an identifier: `Semantics(identifier: 'signIn', child: …)`. A flow can also find them by their words, role and place; an identifier keeps finding them after the words change.

## What It Does

Started by `rehearse`, the driver dials back to it on this machine and answers its calls: what is on screen (the semantics tree), taps, presses, drags, text and keys as a person makes them, whether the screen is still, a picture of it, and the app's network on or off. Started by hand, with no runner to dial, it stays off and the app runs as usual.

- An app that initializes Flutter's binding itself must do it before its first `await`, as most do.
- `network: offline` cuts the app's own sockets and HTTP (`HttpClient`, `package:http`, `dio`, web sockets). It cannot reach native network stacks, other isolates or plugins. An app that syncs when the network comes back can listen to `RehearseDriver.network`.
- What the app prints, and the errors it does not catch, go to the runner beside the step they happened in. The app's own error handlers (Crashlytics, Sentry) still run.
- An app whose words come at run time, not from translation files, can pass `texts: (key) => …` to `RehearseDriver.run`.

How it works, and the protocol it speaks, are in [DESIGN.md](../../docs/DESIGN.md).

## Developing It

`cargo xtask driver`, from the repo's root, checks the formatting, runs the analyzer and the unit tests (`flutter test`), builds [the example app](example) for this desktop with the driver in it, and runs Rehearse's flows against it. It needs Flutter's `bin` folder on the PATH.

## Licence

[MPL-2.0](LICENSE): changes to this package's own files must be published; the app it is compiled into stays its owner's, under any licence.
