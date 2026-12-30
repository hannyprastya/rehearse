<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo/logo-dark.svg">
    <img src="assets/logo/logo-light.svg" alt="Rehearse" width="240">
  </picture>
</h1>

<p align="center">
  UI tests in YAML for desktop, mobile and web apps, that an AI agent can write by using the app.
</p>

<p align="center">
  <a href="docs/DESIGN.md">Design</a> ·
  <a href="#try-it">Try it</a> ·
  <a href="skills/rehearse/SKILL.md">The skill for agents</a> ·
  <a href="https://github.com/hannyprastya/rehearse/issues">What's next</a>
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/runner-AGPL--3.0-blue" alt="Runner: AGPL-3.0"></a>
  <a href="packages/flutter_driver/LICENSE"><img src="https://img.shields.io/badge/driver-MPL--2.0-blue" alt="Driver: MPL-2.0"></a>
  <img src="https://img.shields.io/badge/flutter-3.50%2B-02569B" alt="Flutter 3.50+">
  <a href="https://github.com/hannyprastya/rehearse/releases/latest"><img src="https://img.shields.io/github/v/release/hannyprastya/rehearse" alt="Latest release"></a>
  <a href="https://pub.dev/packages/rehearse_driver"><img src="https://img.shields.io/pub/v/rehearse_driver" alt="rehearse_driver on pub.dev"></a>
</p>

---

https://github.com/user-attachments/assets/d26a4d4c-a850-418b-b6a9-fa34f7868fdc

A flow is the steps a person takes, written down. Rehearse starts the app, takes them, and checks what it shows:

```yaml
# flows/sign-in.yaml
name: sign in
app:
  windows: build/windows/x64/runner/Release/my_app.exe
  android: { apk: build/app/outputs/flutter-apk/app-release.apk, package: com.example.my_app }
steps:
  - setText: { id: pin, to: "1234" }    # the field the app named `pin`
  - tap: { id: signIn }
  - see: { t: home.welcome }            # by translation key: rewording breaks nothing
  - notSee: { id: pin }
```

```text
$ rehearse test
sign in  (flows/sign-in.yaml)
  ok        1 setText  563ms
  ok        2 tap  275ms
  ok        3 see  175ms
  ok        4 notSee  173ms
  => passed

1 passed, 0 failed, in 3.1s
Results: rehearse-results/2026-12-13_03-20-20/report.html
```

Every step waits for the screen to settle and for its element, so a flow needs no sleeps. A failed step leaves a bundle (the error with the nearest matches, the screen's tree, a screenshot, the app's log) that a person or an agent can read to fix the flow or report the bug.

**Any app, two ways in.** The flows, steps and selectors are the same either way:

- **From outside, for any app.** A native Windows, macOS, Android or iOS app, or any web page (React, plain HTML, anything a browser shows), is driven as it is installed, release build included, through what the platform gives a screen reader: UI Automation, the Mac's accessibility API, UIAutomator, XCUITest, the browser's DevTools. The app carries nothing of Rehearse: `driver: outside` in its block.
- **From inside, for Flutter.** A Flutter app's test build carries Rehearse's driver, which sees what Flutter knows: when a frame is drawn, its translation keys, its own HTTP and log. Steps wait on the app itself, never on a guess.

What the system draws over an app (a permission dialog, the PIN prompt, a file dialog, an alert) is driven from outside beside either, with `system:` steps.

## Install

macOS and Linux:

```sh
curl -fsSL https://github.com/hannyprastya/rehearse/releases/latest/download/install.sh | sh
```

Windows (PowerShell):

```powershell
irm https://github.com/hannyprastya/rehearse/releases/latest/download/install.ps1 | iex
```

Each script checks the download against the release's `SHA256SUMS`, installs `rehearse` (to `~/.local/bin` on macOS and Linux, `%LOCALAPPDATA%\Programs\rehearse` on Windows), and updates when run again. Check it with `rehearse --version`. To pin a version or choose another folder, pass `REHEARSE_VERSION` or `REHEARSE_INSTALL` to the shell (`curl -fsSL …/install.sh | REHEARSE_VERSION=1.0.0 sh`, or `$env:REHEARSE_VERSION = '1.0.0'; irm …/install.ps1 | iex`).

To install by hand, download the archive for your machine from [the latest release](https://github.com/hannyprastya/rehearse/releases/latest) (Windows x64, macOS Apple silicon and Intel, Linux x64 and arm64), check it against `SHA256SUMS` or `gh attestation verify <file> --repo hannyprastya/rehearse`, unpack it and put `rehearse` on your PATH. The macOS binaries are signed and notarized by Apple; a Mac checks that online the first time a downloaded one runs. The Windows one is not signed yet, so SmartScreen may warn. Or build it from a clone, with Rust installed:

```sh
cargo install --path crates/rehearse-cli
```

A Flutter app also takes a Dart package into its test build; any other app needs nothing.

**Any app, from outside.** Name its build in the flow's `app:` and add `driver: outside`. The same flow can name it on each platform:

```yaml
app:
  windows: build/my_app.exe
  macos: build/MyApp.app/Contents/MacOS/MyApp
  android: { apk: build/app-release.apk, package: com.example.myapp }
  ios: { app: build/MyApp.app, bundle: com.example.myapp }   # a simulator's build; `device:` beside it for a wired iPhone
  web: https://localhost:3000                                # or a folder of static files
  driver: outside
```

Give the elements flows need an identifier where the toolkit has one: an `AutomationId` on Windows, `.accessibilityIdentifier` on macOS and iOS, a `resource-id` on Android, `data-testid` on the web. Words and roles (`tap: { text: Sign in, role: button }`) find the same control on every platform where ids differ. On a Mac, the terminal that runs `rehearse` needs Accessibility and Screen Recording allowed; Android needs `adb`, iOS Xcode, the web Chrome or Edge.

**The driver, in a Flutter app.** Add the package, then give the test build an entry of its own, beside `main.dart`:

```yaml
# pubspec.yaml
dependencies:
  rehearse_driver: ^1.1.0                      # from pub.dev, the version your `rehearse` is
```

```dart
// lib/main_rehearse.dart
import 'package:rehearse_driver/rehearse_driver.dart';
import 'main.dart' as app;

void main(List<String> args) => RehearseDriver.run(app.main, args: args);
```

```sh
flutter build windows -t lib/main_rehearse.dart       # or linux, macos
flutter build apk --release -t lib/main_rehearse.dart
```

Release builds come from `lib/main.dart` as before and never carry the driver; `rehearse check --release <build>` fails a build that does, as a line for the pipeline that ships. Give the elements flows need an identifier: `Semantics(identifier: 'signIn', child: …)`. Editors check flows as you write them with the JSON Schemas in [schema/](schema): in VS Code's YAML extension, put `# yaml-language-server: $schema=<path>/flow.schema.json` at a flow's top, or print one with `rehearse schema`. [The driver's README](packages/flutter_driver/README.md) has the details, Android's included.

## Try it

The repo's example app has flows for each part of the driver. With Flutter and Rust installed:

```sh
git clone https://github.com/hannyprastya/rehearse
cd rehearse
cargo xtask driver
```

It checks and tests the driver, builds the example for this desktop with the driver in it, and runs its flows end to end; with an Android emulator or device attached, the Android flows too. To run them yourself, `cd packages/flutter_driver/example` and `rehearse test`.

For apps without Flutter, and products with a server, see [examples/](examples): one flow on a plain Win32 app, a plain Java Android app and plain SwiftUI apps for iOS and macOS, none with anything of Rehearse inside; a plain HTML page signed in to and synced offline; a shop's till that sells offline and syncs, checked through its server's API; and a team's two apps on one phone, a code passed between them and a leave approved with the device's PIN. `cargo xtask examples` builds and runs them.

## With an AI agent

An agent explores the running app the way a person would, then keeps what worked as a flow that replays with no agent in the loop.

**Claude Code, through MCP.** From your app's folder (where `rehearse.yaml` and `flows/` are):

```sh
claude mcp add rehearse -- rehearse mcp
```

It can then start the app, read its screen (each element named by a ref, such as `e12`), take any step, see what changed, and save the steps that passed as a flow, each ref written as the plainest selector that finds that element alone. `run_flow` replays it from a fresh start.

**Claude Code, through a shell.** Install the skill, which teaches the loop command by command:

```text
/plugin marketplace add hannyprastya/rehearse
/plugin install rehearse@rehearse
```

```sh
rehearse session start flows/sign-in.yaml   # the app, kept running (or `rehearse studio`, to watch it work)
rehearse tree                               # e1 textField "PIN" id=pin, e2 button "Sign in" id=signIn …
rehearse setText e1 1234
rehearse tap e2                             # answers with what changed: + new, - gone, ~ changed
rehearse steps --out flows/new.yaml         # what passed, as a flow
rehearse test flows/new.yaml                # from a fresh start
```

**Any agent.** The skill is plain Markdown: [skills/rehearse/SKILL.md](skills/rehearse/SKILL.md). To have every assistant on a project use it, add a line to the project's `CLAUDE.md` or `AGENTS.md`:

```md
UI tests are Rehearse flows in flows/. Before writing or running one, read https://github.com/hannyprastya/rehearse/blob/main/skills/rehearse/SKILL.md.
```

An agent that has only Rehearse's MCP tools can't start programs (a `run` step, a `setup:` or an app's build it writes itself) or send requests beyond this machine and the hosts your files name, unless the server is started with `--allow-commands`: an app's screen can hold text written to steer it.

## For a Flutter app, next to `integration_test`

The same check in each: sign in, and see the welcome.

<table>
<tr>
<td>

**Rehearse**: a file, the app built once

```yaml
steps:
  - setText: { id: pin, to: "1234" }
  - tap: { id: signIn }
  - see: { t: home.welcome }
```

</td>
<td>

**`integration_test`**: Dart, compiled into the app

```dart
testWidgets('sign in', (tester) async {
  app.main();
  await tester.pumpAndSettle();
  await tester.enterText(find.byKey(const Key('pin')), '1234');
  await tester.tap(find.byKey(const Key('signIn')));
  await tester.pumpAndSettle();
  expect(find.text('Welcome back'), findsOneWidget);
});
```

</td>
</tr>
</table>

| | Rehearse | `integration_test` |
| --- | :---: | :---: |
| Desktop apps (Windows, macOS, Linux) | ✅ | ✅ |
| A changed test runs without rebuilding the app | ✅ | ❌ |
| An agent explores the running app, then saves what worked | ✅ | ❌ |
| Android's own screens: a permission dialog, the PIN prompt | ✅ | ❌ |
| Two apps in one flow, for a journey that takes two people | ✅ | ❌ |
| The backend started, and what it recorded checked, in the same file | ✅ | ⚠️ in Dart, by hand |
| A results folder: JUnit, an HTML report, a bundle per failure | ✅ | ⚠️ the test's output |

What it costs: with the driver inside, Rehearse tests a test build. A release build, or an app that isn't Flutter, runs with `driver: outside` instead: the same flows, with fewer abilities (no translation keys unless its block names the files, no app's own HTTP, and waiting for the screen to settle only where the platform can say).

## Features

- [Selectors](docs/DESIGN.md#selectors) by the app's identifiers, translation keys (from its ARB or JSON files), words, role, state, place and size; a selector that matches nothing names the nearest matches.
- [Steps](docs/DESIGN.md#steps): taps, gestures, text, keys, scrolling until something shows, `see` and `notSee`, `read` into a variable, screenshots, `repeat`, `retry`, `when`, and steps several flows share (`flow: flows/shared/sign-in.yaml`).
- [The app itself](docs/DESIGN.md#steps): `launch` again (cleared or not), `stop`, `kill` as Android does under pressure, deep links, `back`, permissions mid-flow.
- [Offline](docs/DESIGN.md#the-flutter-driver): the app's own connections cut, or the whole device's.
- [JavaScript](docs/DESIGN.md#variables-and-scripting): `${…}` holds any expression; `script`, `eval` and `check` run scripts with the flow's variables, `output` and `http`, under a time and a memory limit.
- [The backend](docs/DESIGN.md#steps): `setup:` starts it and waits until it is ready; `http` checks what it recorded, signed in as a test account, asked again until it holds.
- [The system's own screens](docs/DESIGN.md#the-systems-own-screens): on Android, permission dialogs answered (or answered up front), the device's PIN set, typed at the lock screen and taken off again, device keys; on Windows, a file dialog answered; on macOS and iOS, an alert or a permission answered.
- [Apps without the driver](docs/DESIGN.md#drivers) (`driver: outside`): native Windows, macOS, Android and iOS apps, and [any web page](docs/DESIGN.md#any-web-page), driven from outside through the platform's accessibility (UI Automation, the Mac's accessibility API, UIAutomator, XCUITest, the browser's DevTools) with the same flows and selectors. Release builds included.
- [Steps a model judges](docs/DESIGN.md#steps-a-model-judges): `ai: { see: … }`, `ai: { noDefects: true }`, `ai: { read: …, as: … }` for what no selector can say, with your own provider: Anthropic, OpenAI, or any OpenAI-compatible server, a local one included; `--no-ai` skips them.
- [Several apps](docs/DESIGN.md#several-apps-several-people) in one flow, each brought forward on a phone, a value passed from one to the other.
- [Environments](docs/DESIGN.md#environments): the same flows on dev, staging and production, with `rehearse test -e stg`.
- [Plans](docs/DESIGN.md#plans): named sets of flows with their settings, as in Xcode: `rehearse test --plan smoke`, or a button in Studio.
- [Studio](docs/DESIGN.md#studio): `rehearse studio` opens a page where a click on the live screen writes the step.
- [Sessions and MCP](docs/DESIGN.md#sessions) for agents and people exploring by hand; `rehearse inspect` prints the tree as you use the app.
- [Guides](docs/DESIGN.md#guides) written from flows: `rehearse guide` takes the steps with `say:`, each with a picture of what to touch, ringed, in Markdown or HTML, in each language the app has; or as a video: an MP4 and a page that plays it, animated from the run (camera, pointer, captions, typing), in a calm look, a lively one or your own, with music, a voice, subtitles and chapters, rendered inside Rehearse.
- [Results](docs/DESIGN.md#results): `run.json`, `events.jsonl`, `junit.xml`, `report.html`, screenshots, and a bundle per failure; secrets masked in all of them.
- [Hangs and crashes](docs/DESIGN.md#how-a-run-works) told as such, within seconds, even while a step waits; whatever a flow started is stopped, and the device put back, however it ends.

## Platforms

| | Windows | Linux | Android | Web | macOS | iOS |
| --- | :---: | :---: | :---: | :---: | :---: | :---: |
| Any app, from outside (`driver: outside`) | ✅ | – | ✅ | ✅ any page, Chrome or Edge | ✅ | ✅ simulators, a wired iPhone |
| A Flutter app, with the driver inside | ✅ | ✅ | ✅ | ✅ Chrome, Edge | ✅ | ✅ simulators, a wired iPhone |
| The system's own screens (`system:`) | ✅ | – | ✅ | – | ✅ | ✅ |

On Linux, only Flutter apps for now: an outside driver there comes later.

`cargo xtask driver` runs the example's flows end to end on this desktop (Windows, Linux or macOS), in headless Chrome, on an Android emulator (API 35), and on a Mac's booted iOS simulator; CI does the same for every change, all but macOS and iOS.

## Learn more

- [DESIGN.md](docs/DESIGN.md): what Rehearse does, and why, as built.
- [ARCHITECTURE.md](docs/ARCHITECTURE.md): how its code is shaped, and how to add a step, a platform or a driver.
- [The driver's README](packages/flutter_driver/README.md): putting it in an app.
- [The example app](packages/flutter_driver/example) and its flows: one for each part of the driver, Android's own screens included.

## Contributing

Issues and pull requests are welcome; read [CONTRIBUTING.md](CONTRIBUTING.md) first. `cargo xtask check` is what a change must pass, and `cargo xtask driver` runs the Dart driver and the example's flows. Report a security fault in private, as [SECURITY.md](SECURITY.md) says.

## Licence

Changes to Rehearse stay open:

- **The runner and the CLI** (everything outside `packages/`) are under the [GNU Affero General Public License v3.0](LICENSE) (`AGPL-3.0-only`). A changed version, whether distributed or offered to others over a network, such as a hosted test service, must make its source available under the same licence.
- **The Dart driver** (`packages/flutter_driver`), which is compiled into the apps it tests, is under the [Mozilla Public License 2.0](packages/flutter_driver/LICENSE) (`MPL-2.0`). Changes to its own files must be published; the app it is compiled into stays its owner's, under any licence.
- **Your flows** (the YAML files you write) and your apps are yours: running Rehearse on them places no licence on them.

Contributions come in under the same licences: see [CONTRIBUTING.md](CONTRIBUTING.md).
