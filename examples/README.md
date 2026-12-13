# Examples

Small products, each with its apps (and a server, where it has one) and the flows that test
them, run as Rehearse runs your own.

| | What it shows | Runs on |
| --- | --- | --- |
| [`shop/`](shop) | A till sells with a manager's discount, sells again offline, and the sale reaches the server once the till is back online; the server's API, signed in as the manager, says so | Windows (Android builds too) |
| [`team/`](team) | Two apps on one phone: a manager invites, staff join with the code passed from one app to the other and ask for leave, the manager approves with the device's PIN | Android |
| [`web/`](web) | A page in plain HTML, no Flutter and no framework, signed in to and synced offline and back, through the browser's outside driver (`driver: outside`) | Chrome or Edge |
| [`plain/`](plain) | One flow on a plain Win32 app and a plain Java Android app, neither with anything of Rehearse inside, through Windows' UI Automation and Android's UIAutomator (`driver: outside`) | Windows, Android |

Each is a folder with a `rehearse.yaml`: its apps, the server its setup starts, the account its checks sign in as.

```sh
cargo xtask examples          # builds the servers and the apps' test builds, and runs both
cd examples/shop && rehearse test
cd examples/team && rehearse test   # with an Android device or emulator attached
cd examples/web && rehearse test --platform web
cd examples/plain && rehearse test --platform windows   # after `cargo build -p plain-windows`; android: its APK from `android/gradlew assembleDebug`
```

The apps load their words from `lib/l10n/en.json`, which the flows' `t:` selectors read too. Each app's test build starts from `lib/*_rehearse.dart`; its release build from the file beside it, which never carries the driver. The servers are a page of Dart each (`dart:io`, no packages), keeping their data in a JSON file beside the built program.
