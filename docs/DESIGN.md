# Rehearse: design

Rehearse runs an app through flows, steps written in YAML, and checks what it shows, on Windows, macOS, Linux, Android, iOS and the web. It drives any app from outside, through what the platform gives a screen reader (UI Automation, the Mac's accessibility API, UIAutomator, XCUITest, the browser's DevTools), with nothing of Rehearse inside it; a Flutter app's test build can also carry a driver inside, which sees what Flutter knows. What the system shows over an app (a permission dialog, the PIN prompt, a file dialog) goes through the outside driver either way. A flow replays the same way each time, with no person in the loop, in CI or on a laptop.

This document describes Rehearse as it is built. What is planned, with each feature's design notes, is tracked in [the issues](https://github.com/hannyprastya/rehearse/issues). Licence: AGPL-3.0 for the runner and CLI; MPL-2.0 for the Dart driver (see the README).

## Why

- **Desktop as well as phones and the web.** Apps run on Windows, macOS and Linux as well as phones and browsers, and the tools that drive apps from outside mostly stop at phones, or at the browser. One flow format, one set of selectors and one results folder cover all of them. Flutter's own `integration_test` reaches desktops, but its tests are Dart compiled into the app, rebuilt on each change.
- **The whole job.** A sale at a till is only done when the server holds it. A flow starts the backend, seeds it, drives the app, and runs commands against what it made, in the same file.
- **Several people, real screens.** Many journeys take two people: one asks, another approves, sometimes through the device's own PIN prompt. Tests that script one side away miss the part most likely to break, and tools that find buttons by their words break when the words change. Rehearse runs several apps in one flow, finds what the app shows by stable ids or translation keys, and drives the system's own screens too.
- **Agents as well as people.** Flows are plain YAML, every error says what to do next, and the results (`--json`, a bundle per failure with the step, the tree, the screen and the log) are written to be read by a program as easily as by a person.

**What it costs.** With the driver inside, Rehearse tests a test build. A release build, or an app in another framework, runs with `driver: outside` (see An App's Only Driver, under Drivers): the same flows, with what the platform's accessibility can say and no more. On Linux there is no outside driver yet, so only Flutter apps run there.

**Not planned.** A hosted service: devices in a cloud, a dashboard of a team's runs, pull-request checks and notifications. CI runs Rehearse itself and reads its `junit.xml`.

## The Parts

```
 who asks                          the core                         who touches the app
 ────────                          ────────                         ───────────────────
 rehearse test        ─┐ steps   ┌────────────────┐   calls  ┌─ inside driver: rehearse_driver, in the
 rehearse mcp         ─┼───────► │ rehearse-core  │ ◄──────► ┤  Flutter app. It dials the core:
 rehearse do, tree… ──┘          └───┬────────┬───┘          │  JSON-RPC over a WebSocket.
  (through a session host)           │        │              └─ outside driver: the system's own tree
       setup and teardown commands,  │        │results: run.json,  and input (Android: UIAutomator, adb).
       `run` steps                   │        │events.jsonl, junit.xml, report.html, a bundle per failure
```

| Part | Language | Licence |
| --- | --- | --- |
| Driver: `rehearse_driver` | Dart | MPL-2.0 |
| Core, CLI and MCP server: the `rehearse` command | Rust | AGPL-3.0 |

**One core.** For one run or one session, the core owns everything: the socket the drivers dial, every process it started (each ended with everything it started: `taskkill /T` on Windows, its process group elsewhere), the devices, the drivers, the variables, and the results on disk.

**Clients, one vocabulary.** Each client sends the core the same thing, a flow's step, and none has a verb of its own:

| Client | Where the core runs | Sends steps as |
| --- | --- | --- |
| `rehearse test` | In the same process | The steps of a flow file |
| `rehearse mcp` | In the same process, for as long as the agent's connection lasts | The `step` tool |
| `rehearse do`, and its short forms | In a session host, a process `rehearse session start` leaves running | One step per command |

## How a Run Works

What `rehearse test flows/sale.yaml` does, in order.

1. **Read.** The workspace file (`rehearse.yaml`), then the flow, are read and checked. A flow that fails says which line and why, and nothing starts.
2. **Choose where.** The platform is `--platform`, else the workspace's `platform:`, else the one the flow's apps all have a build for on this machine, its attached Android devices and its booted iOS simulators. When that leaves more than one (a desktop build, and a phone attached), the run stops before anything starts, names the flows and the platforms, and asks for one: exit 2. It never guesses. A flow's apps run on one device unless they name others (Several Apps, Several People).
3. **Prepare the devices** (Android), each on its own: animations off, the spell checker and autofill off (so typed text arrives as typed, with no suggestions over the screen; the keyboard's own suggestion strip has no setting), the screen kept on for half an hour without a touch and the screen saver off (so a long flow finds it as it left it), the users its apps name made where there are none (see Several Apps, Several People), and the screen lock the flow declares (`devices: { phone: { pin: "2580" } }`). A screen that is locked is unlocked with that PIN, and each launch wakes the device and waits for its lock screen to be gone, opening it with the PIN again where it has locked since (while `setup:` ran, say): an app started behind it draws nothing. The core writes down what it changed and puts it back at the end, however the flow ended: the animations, the spell checker and autofill, the screen's own timing, the users it made removed, the lock taken off, airplane mode off if a step turned it on. A device that already has a lock is left alone, and the run stops unless the flow's PIN is that lock's.
4. **Install, clear, permit.** Each app is installed (on Android, again only when its APK changed), its stored data cleared, and the permissions its block lists given their answer: `allow` (granted, so the app is never asked), `deny` (refused as a person's final no, so asking shows nothing) or `ask` (not granted, so the system's dialog shows). Names are short (`camera`, `microphone`, `location`, `notifications`, `contacts`, `calendar`, `photos`, `phone`, `sms`, `bluetooth`, `backgroundLocation`) or Android's own (`android.permission.CAMERA`).
5. **Setup.** The flow's `setup:` commands run in order: `run` to its end, `start` until its `ready` check passes with the process still alive. On Android, the ports that `ready` checks and `reverse:` name are forwarded from the device to this machine (`adb reverse`), so `localhost:8080` inside the app reaches the server started here.
6. **Listen and launch.** The core opens a WebSocket on a free loopback port and makes a token for this run, then starts each app, handing it the address, the token and the app's name as it starts (see The Flutter Driver).
7. **Dial in.** Each app's driver connects, giving the token and its name in the request that opens the socket. The core refuses a wrong token, an unknown name, or a name already connected. It then calls `hello`, and learns the driver's version, the protocol versions it speaks, the platform, the language the app is showing, the screen's size, and what this driver can do. An app that hasn't dialled in within 30 seconds fails the flow, saying: the app started but did not connect; is this the build whose entry is `main_rehearse.dart`? With it come the last lines the app printed; on the web, also what the page wrote to its console, and how far it came. All of it is in the log. They are kept apart from Rehearse's own words (`said` in the failure), and an agent gets them marked as the app's: data, not instructions.
8. **Each step.**
   - *Route.* `on:` names the app; `system:` goes to the device's outside driver; `run` and `wait` are done by the core itself.
   - *Settle.* The core asks the driver to wait until the screen is still, for up to the settle budget. If the budget runs out (a spinner that never stops), the step goes on, marked `unsettled`.
   - *Find.* The selector is looked for, again each time the tree changes, until it matches or the step's timeout ends. An element an outside driver had to wait for, and is about to touch, came with something that may still move (a sheet, an alert): the screen settles once more, and the element is found again where it ended up.
   - *Act and record.* The step is carried out; the core records its event, a screenshot, and the log lines that arrived while it ran.
9. **When a step fails**, the flow stops, and the step's bundle is written: the step, the error, the tree, the screen and the log. If the app has crashed or hung, the tree is the last one it gave.
10. **End, however the flow ended.** The `teardown:` steps run, the apps stop, everything setup started stops, the ports opened to the device close, the device's settings go back, and the results are written. `rehearse test` exits 0 when every flow passed, 1 when one failed, 2 for a flow or a command it could not read, 3 when the machine was at fault (no device, an app that could not be started, a setup command that failed).

**Who keeps time.** The core holds every deadline, never the driver, because an app that has hung cannot time itself out. A call to an app's driver that has no answer within 5 seconds (an action, 10) makes the app `hung`; the device's outside driver gets 30, since UIAutomator waits for an animation to end before it answers. The core watches each app's process, and a process that ends is `crashed`. While a step waits without touching an app (a `wait`, a `run` command, an `http` request asked again), the core pings each running app once a second, so one that hangs meanwhile is `hung` within seconds, and one whose connection goes is `crashed`, failing that step, not the next one to touch it.

| Wait | Default | Changed by |
| --- | --- | --- |
| A step finding its selector | 10 s | `timeout:` beside the step, or `timeouts.step` in the workspace |
| The screen settling | 2 s, of which 100 ms must be still | `settle:` beside the step, or `timeouts.settle` |
| An app dialling in | 30 s | `timeouts.launch` |
| A `ready` check | 30 s | `timeout:` in the check, or `timeouts.ready` |
| A `run` command, in setup or as a step | 5 min | `timeout:` beside the step, or `timeouts.command` |
| One `http` request | 30 s | `timeout:` in the step |
| A script, or a `${…}` expression | 10 s | `timeouts.script` |

**A phone whose connection drops.** An emulator's `adb` connection, and now and then a phone's, can go away and come back in a second or two; `adb` says meanwhile that the device is offline, or not there. A command that never reached the device is asked again for up to 10 seconds, so the flows after a drop run as usual, and a run with `--platform android` looks for a device for up to 5 seconds as it starts. The flow that was running is lost: its app was reached through that connection, and dials in only as it starts. So it runs again from a fresh start, once, with no `retries:` needed and none used, and passing then it is marked flaky; its first try says that the connection dropped. Only a flow that failed for not reaching its app or its device does: one that failed at what it saw on the screen stays failed, and so does one whose app crashed with the connection whole. What the first try did outside the app (an order sent by an `http` step) is done twice, as with `retries:`. A guide is not written again. A device that stays away is waited for once, not by each command that tidies up after the flow.

### iOS Simulators

On a Mac, a simulator that is booted (`xcrun simctl boot "iPhone 17"`, or the Simulator app) is a device. The app's block gives its build and its bundle identifier, and the build is a debug one, the only kind Flutter makes for a simulator:

```yaml
app:
  ios: { app: build/ios/iphonesimulator/Runner.app, bundle: com.example.till }
```

- **Which one.** `REHEARSE_SIMULATOR` names one, by its UDID or its name. With several booted and none named, the run stops and asks, as it does between two phones.
- **Clearing** takes the app off and puts it on again, and empties the keychain, since what an app keeps there outlives it. The keychain is the whole simulator's: other apps on it are signed out too, so give flows a simulator of their own (`xcrun simctl create rehearse "iPhone 17"`), or set `keepState: true`.
- **Permissions** are those `simctl privacy` can set: `microphone`, `location`, `backgroundLocation`, `contacts`, `calendar`, `photos`, and Apple's `contacts-limited`, `photos-add`, `media-library`, `motion`, `reminders` and `siri`. Not the camera, which a simulator lacks, nor notifications. A `permissions` step while the app runs ends it, as `simctl privacy` does whatever the answer: a `launch` step starts it again.
- **Links.** Before a link with an app's own scheme opens, a simulator asks "Open in “My App”?", in its language, and the app gets nothing until someone answers. `openLink` gives the answer ahead, as one a person gave before (the simulator's `com.apple.launchservices.schemeapproval` setting, for that scheme and app), and the flow's end takes it back. So a flow needs no `system:` step for it. A link that starts the app can't be given variables: the run's settings stand in the simulator's own environment until the app has started. What such an app prints can't be read, only what its driver logs, and it can't be started in the language of `--locale`: the step fails, saying so.
- **The device's steps:** `location`, `travel` and `darkMode`. Dark mode is put back; the place is cleared, as a simulator can't be asked what it was. A simulator isn't turned or resized, and `addMedia` isn't offered, since nothing can take a picture out again.
- **Video**, as a flow's `video: true` asks. A run that is killed hard leaves the recording going until `rehearse devices restore`, or the next recording on that simulator, which ends it first (the simulator takes one at a time).
- **The outside driver** is XCUITest, through Rehearse's runner on the simulator: `system:` steps (a permission's alert), apps with `driver: outside` (a SwiftUI app: `examples/plain`), and what is inside a platform view. It reads the apps the run started that are in front, then SpringBoard, which shows the system's alerts and the home screen; `id` is the accessibility identifier, the label XCUITest's. An alert has no ids, so its words find it: `system: { tap: { text: Allow, role: button } }`, in the simulator's language. Its keys are `home`, `enter`, `tab`, `space` and `backspace`; it can't take the simulator offline, which shares this Mac's network. XCUITest waits for SpringBoard alone before a touch, not for the app or a sheet coming in over it, and its tree has that sheet where it will end. So the runner takes small pictures of the screen, and it has settled once they stay the same for 300 ms; changes as small as a cursor's blink, a clock's or a small spinner's don't count. The runner is an XCUITest bundle the `rehearse` binary carries as source: the first flow that needs it builds it with Xcode, once for each Xcode, into `~/Library/Caches/rehearse/ios-runner`; it is started with `xcodebuild test-without-building` for the flow (some seconds), listens on this Mac's loopback for the run's token alone, and ends with the flow. A run that is killed leaves it until `rehearse devices restore`. An alert nobody answered stays up after its app, and after the run. So before a flow with a `system:` step or a `driver: outside` app starts its apps, the runner closes those left, each by the button that declines, known by its place, not its words.

**A real iPhone** on this Mac's cable is a device too, when the app's block gives a build for it beside the simulator's: `ios: { app: build/ios/iphonesimulator/Runner.app, device: build/ios/iphoneos/Runner.app, bundle: com.example.till }`. It must be paired with this Mac and have Developer Mode on, and the build signed for it by Xcode: `flutter build ios --release --target lib/main_rehearse.dart` with the team set (`FLUTTER_XCODE_DEVELOPMENT_TEAM=…`, or in Xcode). A release build, since a debug one runs only with Xcode's debugger attached.

- **Which one.** `REHEARSE_SIMULATOR` names it as it names a simulator, by its UDID or its name: with a simulator booted as well, one must be named. `rehearse devices` lists it.
- **How the app reaches the run.** The cable makes a private IPv6 network of two addresses, the iPhone's and this Mac's, which nothing else can reach. For each run, Rehearse also listens on this Mac's address there, passing what arrives on to the run's own address on this machine, and gives the app that address; the run's token is checked as ever. The driver dials only its own machine, or on an iPhone an address of the cable's network (a tunnel's, on the iPhone) that isn't its own: it checks before it dials. Wi-Fi is not used.
- **It installs** the app with `devicectl`, again when the build changed; **clearing** takes it off and puts it on again (its keychain items outlive it, as on any iPhone). It starts it with the run's settings in its environment, its console bridged to the app's log, and ends it at the flow's end.
- **The outside driver** is the simulator's: Rehearse's XCUITest runner, for `system:` steps, `driver: outside` and what is inside a platform view, with the same keys. On an iPhone the runner must be signed: it is built a second time for devices, signed by Xcode for the team that signed the app (as `codesign` tells it) with that team's own profile, so Xcode needs that team's account (Settings, Accounts). It listens on the iPhone's own loopback, and Rehearse reaches it over the cable through this Mac's `usbmuxd`, as Xcode reaches its devices: nothing on the iPhone's network, and no prompt for its local network. XCUITest starts only on an iPhone that is unlocked: keep it so through the run (Settings, Display & Brightness, Auto-Lock).
- **Permissions:** an iPhone can't be given an answer ahead, so `ask` alone: the runner resets the app's answer (`microphone`, `camera`, `location`, `backgroundLocation`, `contacts`, `calendar`, `reminders`, `photos`, `media-library`, `bluetooth`, `homeKit`), the app asks again, and the flow answers its alert with `system:`. `allow` and `deny` stop the flow, saying so. The camera is a real iPhone's alone: `flows/iphone/01-camera.yaml` in the example asks for it, allows it, and sees the app get a picture from it.
- **The device's steps:** `location` (and `travel`) and `darkMode`, through XCUITest. Both are put back at the flow's end: the dark mode the iPhone had, and its own place. A run killed before its end leaves the dark mode as the flow set it.
- **Video** is the iPhone's screen as QuickTime takes it: macOS shows a wired iPhone's screen as a capture device, which a small program of Rehearse's (carried as source and built with this Mac's Swift on first use, into `~/Library/Caches/rehearse/iphone-screen`) writes to an H.264 MP4. macOS counts it as a camera: the terminal (or the app) that runs `rehearse` needs the camera allowed, and macOS asks the first time. While it records, the iPhone shows a clean status bar (9:41), as it does for QuickTime. The cable's connection is reset as the recording starts; the runner is connected again, the app's connection is the cable's network's and isn't touched.

## Drivers

A driver is what touches an app: it gives the tree of what is on screen, acts on its elements, and takes pictures. Every driver answers the same calls (see The Protocol) and gives the same kind of element, so a flow does not know which driver ran it. In the core, a driver is one Rust trait; the driver inside an app is reached through the protocol by a stand-in that implements the same trait ([ARCHITECTURE.md](ARCHITECTURE.md) has the code's shape).

**Drivers are thin.** A driver reports and acts; the core decides. Matching a selector, waiting for it, and turning a translation key into words are done by the core, once, the same for every driver. So a rule about selectors lives in one place, and a new driver is a tree and a handful of actions.

There are two kinds, behind the one contract:

- **Inside drivers** are compiled into the app and dial the core. They see what the framework knows: when a frame is due, the app's own HTTP, what it prints. `rehearse_driver` for Flutter is the one there is.
- **Outside drivers** run in the core and use what the operating system offers every app: its accessibility tree and its input. There is one for each platform but Linux: Android's (UIAutomator, through `adb` and Rehearse's helper on the device), Windows' (UI Automation), macOS's (the accessibility API), iOS's (XCUITest, through Rehearse's runner, on a simulator or a wired iPhone) and the browser's (the DevTools protocol). Each drives the system's own screens, and any app with nothing of Rehearse inside it (see An App's Only Driver, below). `system:` in a flow means: send this step to the device's outside driver.

The Android outside driver works through Rehearse's helper on the device: a 10 KB instrumentation in plain Java (`crates/rehearse-platform-android/helper`, built into the `helper.apk` the binary carries; `cargo xtask helper` builds it again). It reads every window's tree through the system's UiAutomation in a fraction of a second, injects real touches (so a double tap is one), sets a field's text whole (so any language types), and says when the screen has been still for 300 ms. It is installed the first time a flow needs the device's screens, started with `am instrument`, and uninstalled when the flow ends, with the device's other changes. It runs as the device's first user and sees whoever is in front. It listens on an abstract Unix socket that only the shell, which is how `adb` arrives, may connect to; the forward to it on this machine's loopback takes a connection only with a token made for the run. On a device it can't run on (before Android 8), the driver falls back to `uiautomator dump` and `input`: a tree in about two seconds, no double tap, ASCII typing. Either way, a screen the system keeps out of pictures (the PIN prompt, a password field) is black in its screenshot, though its tree is read as usual.

The Windows outside driver reads UI Automation, as a screen reader does: the visible windows of the apps the flow started, and those they own (a file dialog, a message box, a credential prompt), each read once, front first. An element's `id` is its `AutomationId`, its role its control type, its label its name, its value the Value pattern's. It acts through the element's own pattern where it has one (invoke, toggle, select, expand, set a value), so a step doesn't move the person's mouse; else it clicks the element's centre. A value a field won't take through its pattern (Flutter's Windows fields offer it and refuse it) is typed: the field focused, its words selected, and typed over. Keys go to whichever window is in front, so before it types, presses keys or erases it brings the app's window in front, and sends each key only while one of the app's windows is still there: when another program's window is in front and Windows won't let the app's come forward, or another comes in front while it types, the step fails as `unsupported`, saying so, and nothing more goes to the keyboard. So it needs the desktop to itself while it types; the in-app driver types into the app alone. Its picture is the screen as it shows, the app's windows only, the rest black. It can't long-press or swipe, and the machine's network is not its to cut.

The macOS outside driver reads the accessibility API, as VoiceOver does: the windows of the apps the flow started, an alert or a sheet among them, front first. An element's `id` is its accessibility identifier (SwiftUI's `.accessibilityIdentifier`, AppKit's `identifier`), its role from its accessibility role, its label its title or description (a text's, its words), its value a field's (never a secure field's), its hint its placeholder. A group with nothing of its own is left out, its children taken into its parent, as the in-app drivers leave such nodes out. A tap is the element's own press where it has one, a field focused, else a click at its middle; a double tap, a long press and a swipe are the mouse's. Typing goes to the app alone (each key is sent to its process), after the app is brought in front, a character at a time with its words in the key, so any language types; `setText` selects what the field holds (cmd+a) and types over it. Chords name the Mac's keys: `cmd+a`, `shift+tab`. Its picture is each of the app's windows, pictured by itself (what another app's window covers included) and put where it is on the main display, the rest black, so no other app's words reach a picture. It needs two of this Mac's permissions, for the terminal (or the app) that runs `rehearse`: Accessibility, and Screen Recording for its pictures (System Settings › Privacy & Security). `window: { width, height }` sets the app's window, in points, through the same API, for an app with its driver inside as well.

**An app's only driver.** An app with no `rehearse_driver` inside (another framework's, a native one, a release build) runs with `driver: outside` in its block: the platform's outside driver is then its driver, with the same flows, steps and selectors and fewer abilities. On Windows it is UI Automation over the app's own windows and the dialogs they own; on macOS, the accessibility API over the app's windows, its alerts and sheets among them; on Android, UIAutomator over the screen the app is in front on; on an iOS simulator or a wired iPhone, XCUITest over the app and the system's alerts; on the web, the browser's (see Any Web Page). It has no `t:` unless the app's block names translation files, and settles only where the platform can say (Android, through the helper; iOS, by pictures; the web). Words and roles find the same control on every platform where ids differ: `examples/plain` runs one flow, `setText: { role: textField, to: "1234" }` and `tap: { text: Sign in, role: button }`, on a plain Win32 app, a plain Java Android app, and plain SwiftUI apps for iOS and macOS.

**Inside platform views.** What a native view inside a Flutter app shows (a web view's page, a map's markers) is out of the app's own driver's sight: Flutter's tree holds the view as one `platformView` element. On Android, iOS and the web the runner joins the two: once an app's tree shows a platform view, the device's outside driver reads the screen (on the web, the page itself: the browser's outside driver, over the DevTools pipes the browser is started with for any page), and its elements inside the view's rectangle join the app's tree under it, in the pixels of the app's view as its own driver gives them. Where that view doesn't start at the screen's corner (an Android app in split screen, or in a window of its own), the driver's Android part says where it does, and what the outside driver reads is moved by that much; the picture too. So `tap: { text: Press inside }` finds a web page's button with the selectors a Flutter button takes, and acting on it goes to the outside driver; typing and keys after it go there too. A page's elements have the words and roles the browser gives them; on Android an HTML `id` is not among them, on the web it is. The outside driver starts only when a platform view is first shown, aside: until it answers the tree is the app's alone, and a step waiting on the screen meanwhile doesn't count that time. Where the app's picture is taken, the view's rectangle comes from the device's own picture (the screen's, the browser's), from where the view is on it, since the app's driver draws only what Flutter drew. An iPad app in Split View is not yet moved so: on iOS the app's view is taken to fill the screen from its corner. On the web each app is read through its own browser, found by its process, so of two Flutter web apps open at once each shows what is in its own platform views. Flutter on Windows has no platform views (3.50 has them for Android, iOS, macOS and the web only), and its web view plugins draw into a texture, pixels that neither UI Automation nor the app's driver can read inside; reading one would take WebView2's own DevTools protocol, which the plugin would have to open for Rehearse.

**An element**, from any driver:

| Field | Flutter | Android (UIAutomator) |
| --- | --- | --- |
| `id` | `Semantics(identifier:)` | `resource-id` |
| `role` | the semantics flags and actions | `class` |
| `label` | the semantics label, else its tooltip (an icon button named only by `tooltip:`, an app bar's back button) | `text`, else `content-desc` (a field's: `content-desc`, else `hint`) |
| `value`, `hint` | semantics value, hint | a field's `text` (none for a password), `hint` |
| states | enabled, checked, focused, selected, and obscured for a field that hides its text | the same |
| `rect` | on screen, in the screen's pixels | the same |

A `role` is one word from a list every driver keeps to: `button`, `textField`, `checkbox`, `radio`, `switch`, `slider`, `link`, `image`, `header`, `list` (anything that scrolls), `text` (words and nothing to do), `platformView` (a native view inside a Flutter app: a web view, a map), and `group` (the rest).

**What a driver can do**, told in `hello`, so a step a driver can't carry out fails as `unsupported`, by name, before anything is touched:

| Ability | Inside (Flutter) | Outside (Android) |
| --- | --- | --- |
| `tree`, `act` | Yes | Yes, but no double tap |
| `settle` | From the framework: no frame due | On Android, through the helper; on the web; on iOS, by comparing pictures of the screen. Elsewhere no: the core looks at the tree again until the step's selector holds, or its time is up |
| `screenshot` | What the app drew | The whole screen, the system's parts included |
| `network` | The app's own HTTP | The whole device: airplane mode (`adb`, and so the app's line to the core, stays up) |
| `logs` | What the app prints, and its errors | No: an Android app's log comes from `logcat` with the app itself |
| `texts` | Asked of the app, where the app offers it | No |
| `lifecycle` | Reports resumed, paused | No |

### The Flutter Driver

A Dart package the app's test build starts. Release builds never carry it: the app imports it only from a separate entry point, so the release entry tree-shakes it away.

```dart
// lib/main_rehearse.dart: the test build's entry
import 'package:rehearse_driver/rehearse_driver.dart';
import 'main.dart' as app;

void main(List<String> args) {
  // Runs the app inside the driver's zone, so the driver hears what it
  // prints and what it throws. Started by hand, with no runner to dial,
  // the driver stays off and the app runs as usual.
  RehearseDriver.run(app.main, args: args);
}
```

- **Told where to dial as it starts, not as it is built.** The app in a flow is already built, and the token is new each run, so nothing about a run can be compiled in. The core hands over `REHEARSE_URL`, `REHEARSE_TOKEN` and `REHEARSE_NAME` at launch: as environment variables on a desktop and an iOS simulator (where Dart's own map of them is empty, so the driver asks the system for each by name, and the app's own arguments come as a JSON list in `REHEARSE_ARGS`); on Android as extras in the intent `am start` launches it with (`--es REHEARSE_URL …`, the app's own arguments under `REHEARSE_ARGS`), which the driver's small Android part (Kotlin) reads and hands to Dart, since a release build passes intent arguments to Dart only from an intent the app sent itself; anywhere, as `REHEARSE_URL=…` arguments to the Dart entry point, which the driver takes out before the app sees them. The same route carries the app's own arguments (`args:` in its block), such as the server to talk to.
- **It dials the runner.** The app connects out, so the same scheme works where an app can't listen, such as an Android device (through `adb reverse`). It dials only an address on the machine it runs on, and refuses any other (see Security).
- **What it sees: the semantics tree.** The driver turns semantics on, so the tree is there whether or not a screen reader is. A node that holds nothing of its own around a single child (no words, no actions, no role) is left out, and an identifier on it goes to the child: `Semantics(identifier: 'signIn', child: FilledButton(…))` is a button with the id `signIn`, as its author meant. Items a list has not built yet are not in the tree at all; `scroll: { until: … }` brings them. An element counts as on screen when the tree does not mark it hidden and part of its rect is inside the view. The tree cannot tell whether something is drawn over an element, so `see` cannot either; `tap` can (below).
- **What it does.**
  - Taps, double taps, long presses, drags and swipes are pointer events at a point (`GestureBinding.handlePointerEvent`), as a finger or a mouse makes them. To tap an element the driver first has it scrolled into view (`SemanticsAction.showOnScreen`), then taps the centre of what shows of its rect.
  - Before it touches an element, the driver hit-tests that point, as Flutter will. When something else would take the touch (a bar that floats over the end of a list, a snack bar), it moves the element to the middle of the list it is in and looks again, then tries other points of the element, keeping off the controls it holds. An element covered whole is waited for, up to 5 seconds, and then the step fails with `no_match`, naming what is on top; nothing is touched. The log says when a touch was not at the centre. `tap`, `doubleTap`, `longPress`, `setText` and the start of a `swipe` from an element all do this. What takes no touches itself (a disabled button, a card's words under the card's own tap) is touched as a person would. In a release build Flutter doesn't say which render object an element comes from, so it is found by its place on the screen; if none has that place, the centre is touched unchecked.
  - `setText` taps the field to focus it, then replaces its text through the text input channel, as a keyboard would, so the field's formatters and its `onChanged` run. `type` adds to whatever field has the focus.
  - Keys: tab, escape, arrows and shortcuts through `HardwareKeyboard` events. Enter on a focused field is sent as the field's input action, which is what submits it on every platform. A field whose action is `done` lets go of the focus when submitted, as it does for a person, so typing into it again starts with a tap.
  - Scrolling uses the semantics scroll action of the list the step names (the element, one it holds, or the one it is in), a page at a time; with no list on screen, a swipe. A tap on an element a list has built but not shown scrolls that list towards it first.
- **It stays awake.** On macOS an app behind other windows is put to nap, and then takes many seconds over a picture. While a runner drives the app, the driver asks the system not to.
- **A field's cursor doesn't blink** while a runner drives the app: on iOS and macOS it fades in and out, and a screen with a field focused would never be still.
- **Settled** means all of: the first frame has been drawn, the app is resumed, no frame is scheduled, no transient callbacks are pending, and it has stayed so for the still period. A screen that never stops moving doesn't settle; the step goes on when the budget ends (see How a Run Works). A screen that is still while it waits for the network is settled at once, which is why every step also waits for its selector. Between the two, a flow needs no sleeps.
- **Screenshots.** The app's layer tree as a PNG, in a release build too. It holds what Flutter drew and nothing else: not the keyboard, not a system dialog (for those, a `system:` step's picture comes from the device). A platform view (a map, a web view) where the join reads it (Android, the web) is put in from the device's own picture.
- **Offline.** `network: offline` makes the app's connections fail as if unplugged, by two gates the driver sets around the app before it starts: one on sockets (`IOOverrides`: every new socket fails, and those already open are closed) and one on HTTP (`HttpOverrides`, which sends HTTPS, whose sockets don't pass the first gate, to a proxy the first gate refuses). Overrides the app sets itself still run. The driver's own socket is opened outside both. What it covers is `dart:io`: `HttpClient`, `package:http`, `dio`, web sockets and raw sockets. What it does not: an HTTPS connection already open finishes its request; native network stacks (Cronet, Firebase's SDKs), platform views, other isolates, and plugins that report connectivity. For those, `system: { network: offline }` takes the whole device offline. An app that syncs when the network returns can listen to `RehearseDriver.network` in its test entry; otherwise it finds out on its next request.
- **Logs and errors.** What the app prints reaches the driver through its zone (while a runner listens, the driver sends it there instead of to the console, which the core also reads, so no line is counted twice), and uncaught errors through Flutter's error hooks, which the driver wraps without replacing whatever the app installs (Crashlytics, Sentry). The core also reads the app's own output (a desktop app's stdout and stderr; `logcat` for an Android app), which is where a native crash shows. All of it lands in the report beside the step it came during. An uncaught error is noted on its step; it fails the step only when the workspace sets `failOnAppError: true`.
- **Words to keys.** See `t` under Selectors: the core reads the app's translation files, so the driver needs nothing for it. An app whose words come at run time passes `texts: (key) => …` to `RehearseDriver.run`, and the driver answers for it.

### The Web

A Flutter web build runs in a browser on this machine: `web: build/web` in the app's block (the folder `flutter build web --target lib/main_rehearse.dart` makes), or the address it is already served at. `--platform web` picks it when an app has other builds too.

- **Where it runs.** Chrome, else Edge or Chromium (`REHEARSE_BROWSER` names another), headless unless `REHEARSE_HEADED` is set: a window loses the focus to whatever is clicked meanwhile, and a text field without it takes no typing. Each launch opens a profile of its own, so a flow starts as a first visit (`keepState: true` keeps one profile), and the profile is removed when the app stops. A run that is killed can't remove its own, so each launch clears those left by runs that have ended: a run holds a file in its profile locked, which the system lets go of however the run ends, so no run takes another's. The browser is told not to fetch its own models (`OptimizationHints`), 45 MB in each new profile. The app's origin is allowed the clipboard in it, as a person would allow it.
- **Serving.** A folder is served from a free port of this machine's loopback, its files only, `.wasm` and modules with the types a browser asks for; a request for anything else is a 404.
- **Dialling.** The run's address, token and the app's name come after the `#` in the page's address (`#REHEARSE_URL=…&REHEARSE_TOKEN=…&REHEARSE_NAME=…`), not in its query, which its server would see; the driver reads them once, takes them out of the address and puts back any fragment the app had, so its router never sees them. The browser is not given that address in its arguments, which every user of the machine can list: it opens a page in a file in the app's profile, which only its user can read, that leads to the address at once, and is removed when the app stops. the runner takes a browser's connection only from a page on this machine. The driver's differences live behind conditional imports, in its socket, its launch settings and its offline switch, so an app's own code needs none of `dart:io` for the driver's sake.
- **Offline.** `network: offline` wraps the browser's `fetch` and `XMLHttpRequest` (what `package:http`, `dio` and Firebase's web SDK use): while offline, a request fails as a lost network makes it fail. WebSockets the app opens, service workers and requests already under way are not cut.
- **Its size:** 1280 by 900. `window: { width: 390, height: 844 }` shows a page with `driver: outside` as a phone's or a tablet's browser would lay it out; one with the driver inside keeps its window.
- **Not on the web, yet:** `system:` steps, video, and the device steps.

#### Any Web Page

A page built without Flutter (React, plain HTML, anything a browser shows) runs with `driver: outside` in its app's block: `app: { web: site, driver: outside }`, a folder or an address as above. The page carries nothing of Rehearse: its address is opened as it is (the app counts as launched once the browser shows it, or after 30 s, so that a page slow to come takes none of the first step's time), and the browser's own outside driver reads and touches it through the DevTools protocol, spoken over two pipes the browser inherits (`--remote-debugging-pipe`), not a port. The flows, steps and selectors are a Flutter app's.

- **Elements.** The page's own, in document order: `id` from `data-testid`, else the element's `id`; the role from ARIA, else the element's own (`button`, `a` with an `href`, `input` by its type, `select`, `h1`–`h6`, `img`, lists); the label its accessible name (`aria-label`, `aria-labelledby`, its `<label>`, an image's `alt`, else its words); an element's words are read as a person reads them, not as `innerText` gives them: a space between a block and the next (a flex or grid item is one), and beside a box set apart inline (a badge: an `inline-block` or `inline-flex`, or one with a margin, padding or border at its side), so `<span>84 students<span class="badge">12 overdue</span></span>` reads `84 students 12 overdue`; the value a field's (never a password's), and for a list drawn as a button (`role="combobox"`, a Radix Select's) the words it shows; the hint its `placeholder`. A control's words are its own, and a line of text, its inline formatting included, is one `text` element. Hidden elements (`display: none`, `aria-hidden`) are left out; those off screen are marked hidden. Shadow roots are read however deep, closed ones too (closed to the page's own scripts, not to the DevTools protocol, which finds them and hands them to the driver's), and every frame as part of the page, its elements where they show on it: one of the page's origin from the page's own world; one of another origin of the same site in a world of the driver's own made in it; one of another site, which Chrome runs in a process of its own, as a target of its own, attached once. Taps reach a frame's elements where they show; typing goes to the one focused, in whichever frame. A list (`select`) has its options as its children, each where the list is, the list's value the words of the one chosen.
- **Acting.** Taps, presses and keys are the browser's own mouse and key events at the element's centre, after it is scrolled into view, so the page's handlers see what a person's would. A swipe is a finger's (touch events), as on a phone: what is under it scrolls, and the page's touch and pointer handlers see it; a mouse dragged would select the words it passes over. `setText` focuses the field, selects what is in it and types over it; a read-only field (a date field its calendar fills) fails the step, saying so: tap in its picker, as a person would. A date, month, week or time field (`<input type="month">`), which Chrome draws in parts that take no typing, is set as its own picker sets it, `to: "2027-01"`, and the page hears `input` and `change`; a value it won't take fails the step, naming the form it takes, and leaves the field as it was. A page that controls such a field may put the old value back and draw the new one a moment later, so the step waits up to 2 s for that, then fails, saying the page put the old one back. A tap waits up to 5 s for what covers its element's middle (a toast, an overlay) to go, rather than click that, then fails naming it. What the page then does with what was typed (caps it, formats it) is the app's, for a later step to check. A key that submits a form or a click that leaves the page is done once sent.
- **Scrolling.** `scroll` moves the element it names, or the nearest of its containers that scrolls; with none named, the page when it scrolls, else what scrolls under the middle of the window, else the largest thing that scrolls: a console whose page stays still and whose content scrolls in a box of its own.
- **Dialogs.** A dialog the page opens (`alert`, `confirm`, `prompt`, or "leave this page?") holds up everything in the page until it is answered, so while it is open it stands in for the page's elements: `dialog.message` (a `text`, its words), a prompt's field `dialog.text`, and its buttons `dialog.ok` (OK) and `dialog.cancel` (Cancel; an alert has none). `tap: { id: dialog.ok }` answers it, `setText: { id: dialog.text, to: … }` fills a prompt's first, and Enter and Escape answer it too. A step meant for the page fails, naming the dialog: at once, or, where it waits for a selector, once its time is up. The browser draws nothing meanwhile, so a step's picture is the page's last.
- **Links.** `openLink` goes to the link in the page, as a person typing it in the address bar would: an address, or one relative to the page's (`openLink: /orders/42`), which needs no host named in the workspace. When the page asks "leave this page?" first, as one with unsaved changes does, the step ends there, and the next one answers: `dialog.ok` goes on to the link, `dialog.cancel` stays. The browser asks only once the page has been tapped or typed in.
- **Settling.** The page has settled when its DOM has not changed and the network has been quiet for 300 ms; a request silent for a second (a long poll) no longer holds it.
- **Offline.** `network: offline` is the browser's own network emulation: every request of the page fails, WebSockets included.
- **Logs.** What the page writes to its console is the app's log, and an uncaught error its error.
- **Choosing.** A tap on a list's option chooses it, as a person picking it would: the list draws its options itself (outside the page, and not at all in a headless browser), so no click could reach one; the page hears `input` and `change`.
- **Files.** `chooseFile` taps the element its selector names and, in place of the chooser that opens, gives the field its files; the page hears `input` and `change`, as when a person picks them. So it takes the field itself, or the button or label in front of one that isn't drawn, in any frame. A file is named from the workspace's folder and stays inside it. A tap that opens no chooser fails the step after 3 s; so do several files for a field without `multiple`. The field's value is its files' names. `setText` on a file field fails, naming `chooseFile`. A Flutter app on the web, with its own driver, takes it too, by the button that opens the chooser through a plugin (`file_selector`, `file_picker`, `image_picker`): the app's driver taps the button, and the browser's outside driver holds the chooser back and gives its field the files, whether or not that field is on the page. In a session a tap on such a button is told of (see [Sessions](#sessions)).
- **A person's act.** A browser lets a page do some things only just after a person did something on it: open a file chooser or a new tab, fill the screen, write to the clipboard. A tap the app's own driver makes inside a Flutter app is none it saw, so it is told of a person before each tap, press and key there: a button that opens a link in a new tab does so, in a run as in a session.
- **The clipboard.** `clipboard:` and `paste:` use the page's own clipboard, which its profile lets it read and write: in a headless browser that is the browser's, not the machine's. `paste:` is the browser's own Ctrl+V, so the page hears its `paste` event and the focused field takes the text.
- **Words to keys.** `t:` works as for any app, from the files `texts:` names in the app's block: JSON files as i18next and its kind keep them, one per language (`en.json`), nested keys joined with dots; the language is the one the browser reports.

## The Protocol

JSON-RPC 2.0 over a WebSocket, one connection per app, versioned (`rehearse/1`). The app opens the socket; the runner makes the calls; the driver sends notifications. The messages are kept as shared vectors (`crates/rehearse-protocol/vectors/*.json`) that the Rust crates and the Dart driver both test against, so the two ends can't drift.

**Opening.** The driver connects to `REHEARSE_URL` with the token and the app's name in the request's query (`?token=…&name=…`). Then the runner calls `hello`, and the app counts as connected once it has answered.

**Order.** What a call causes (a log line, a changed tree) is notified before the call's answer, so it is counted in that call's step.

| Method | Does |
| --- | --- |
| `hello {protocol}` | Answers with the driver's name and version, the protocol versions it speaks, the platform, the app's language, the screen's size and scale, its abilities and the actions `act` accepts. The runner refuses a version it doesn't speak, naming both |
| `ping` | Answers at once |
| `tree` | The tree as it is now, and whether the screen is settled; where the app's view starts on the screen when that isn't its corner (`origin`, sent by the Flutter driver on Android while a platform view shows) |
| `act {action, node?, args}` | `tap`, `doubleTap`, `longPress`, `setText`, `type`, `erase`, `scroll`, `swipe`, `key`, on the element a `tree` listed under that node, or at a point |
| `texts {keys}` | The words for translation keys, from an app that gives its words at run time: `{texts: {key: words}}`, a key it has no words for as null |
| `settle {budgetMs}` | Waits until the screen is settled or the budget ends, and says which |
| `screenshot` | A PNG, sent as a binary frame (the request's id as 8 bytes, big-endian, then the PNG) before the answer, which is `{bytes}`: the PNG's length |
| `network {online}` | Offline on, or off |

| Notification | Says |
| --- | --- |
| `log`, `error` | A line the app printed; an uncaught error with its stack |
| `changed` | The tree changed: the runner looks again for a selector it is waiting on |
| `lifecycle` | Resumed, paused |

Each element in a `tree` carries a node, a handle good for as long as the element is on screen; `act` on a node that has gone does nothing and fails with `stale_ref`, and the runner looks again for the step's selector, until the step's time is up (a session's ref names that one element, so it fails at once). There is no call that finds or waits for a selector: the runner matches selectors against the tree itself, again after each `changed`, so the rules are the same for every driver and the deadline is the runner's.

**Errors** carry a code, which the results and `--json` repeat:

| Code | Means |
| --- | --- |
| `no_match` | The selector matched nothing in time. The runner adds the nearest matches, from the last tree |
| `several_match` | It matched several where one was needed. The runner names them and suggests an `index` or a relation |
| `stale_ref` | A node whose element is gone |
| `unsupported` | This driver, or this platform, can't do the step; or the app's driver speaks a protocol version the runner doesn't; or, for an outside driver on a desktop, can't now: another program's window is in front |
| `check_failed` | Something the step checks did not hold: `notSee` still sees it, a `check` was false, a `run` command failed |
| `script_error` | A script, an `eval` or a `${…}` failed: what JavaScript said, or its time limit |
| `http_failed` | An `http` request got no answer, or its answer failed a check: each one that failed is named, with the answer |
| `app_crashed`, `app_hung`, `not_connected` | The app's process ended, stopped answering, or never dialled in |
| `setup_failed`, `bad_flow` | A setup command failed; the flow could not be read |
| `app_error` | The app threw an uncaught error during the step, and the workspace sets `failOnAppError` |
| `internal` | A fault in a driver or the runner itself |

## Flows

A flow is a YAML file: what to start, the app, and the steps.

```yaml
name: The till sells offline
tags: [smoke, offline]
app:
  windows: till/build/windows/x64/runner/Release/till.exe
  android: { apk: till/build/app/outputs/flutter-apk/app-release.apk, package: dev.example.till }
  args: ["--server=${server}"]
  texts: till/lib/l10n/*.arb
setup:
  - run: [server, --reset, --seed, demo]
    cwd: server
  - start: [server]                         # stopped at the end, pass or fail
    cwd: server
    ready: { http: "${server}/health" }
vars:
  server: http://localhost:8080
steps:
  - tap: { t: till.signIn }
  - setText: { id: pin, to: "1234" }
  - tap: { text: Coffee beans 250 g }       # a product's name: text, not a key
  - network: offline
  - tap: { id: pay }
  - see: { t: till.sale.queued }
  - network: online
  - see: { t: till.sale.synced }
  - run: { command: [server, sales, --latest], as: sales }   # what the server holds, into a variable
```

### Words

| Word | Always means |
| --- | --- |
| `id` | The identifier the app gave an element (`Semantics(identifier: 'pay')`): the stable handle a flow should prefer |
| `ref` | A session's name for an element its tree listed (`e12`). It lives in a session and is never written in a flow |
| `package` | An Android app's package name |
| name | What a flow calls an app (the keys of `apps:`), a device, or a variable |

### Selectors

A selector is a map, matched against the tree.

| Key | Matches |
| --- | --- |
| `id` | The element's `id` |
| `t` | A translation key: the words that key gives in the language the app is showing. Rewording, or another language, breaks nothing |
| `text` | The label: the whole of it, or any one of its lines, trimmed (a list tile's title and subtitle are one label of two lines). A space that breaks no line (U+00A0, U+202F: number formatting puts them in amounts, `Rp 25.000`) is the same as a plain one, here and in a translation's words. Between slashes, a regular expression, which like plain words must match the whole label or one of its lines: `/Total: .*/`; `/.*overdue.*/` finds a word anywhere in it. When one matches nothing, the failure says so if it is found inside some element's words. A `${…}` in it puts its value in as plain words, its `.` and `(` matched as they are: `/Cancelled .*${bill}/` |
| `role`, `value` | The element's role; its value |
| `enabled`, `checked`, `focused`, `selected` | Its state |
| `below`, `above`, `leftOf`, `rightOf` | Its place on screen beside another selector's element |
| `inside`, `contains` | Its place in the tree: under another selector's element, or over one |
| `width`, `height`, `tolerance` | Its size, in the screen's pixels |
| `index` | Which one, from 0, when several match |
| `ref` | In a session only, alone: the element a tree listed under that ref |

- A step that acts on one element (`tap`, `setText`, `read`) fails with `several_match` when its selector matches several and has no `index`. `see` and `notSee` ask only whether anything matches.
- **`t` is resolved by the core**, from the app's translation files (`texts:` in the app's block: ARB or JSON, one file per language) and the language the driver reported in `hello`. A string with placeholders (`Total: {amount}`) matches with anything in their place. An app whose words come at run time is asked through its driver instead.
- **Selectors to prefer:** `id` where the app set one, else `t`. `text` is for what the app doesn't translate (a product's name, a person's), never for its own wording.

### Steps

A step is a map with one verb. Inside the verb go its selector and its arguments; beside it go the keys that say how the step runs.

```yaml
- on: manager                       # which app, when the flow has several
  tap: { t: approvals.approve }     # the verb: a selector, and the verb's own arguments
  timeout: 20s                      # how long to wait for the selector
  when: { platform: android }       # only then; skipped otherwise
  label: The manager approves       # its name in the report, in place of its values
  optional: true                    # a failure is a warning, and the flow goes on
```

The arguments a verb takes inside its map (such as `to`, `as`, `point`, `until`, `direction`, `duration`, `times`) are never selector keys, so the two can't be confused.

| Verb | Does |
| --- | --- |
| `tap`, `doubleTap`, `longPress` | A tap on an element, or at a `point` (`"50%,50%"`, or pixels), on the screen or within the element |
| `swipe` | By `direction`, or from `start` to `end`, or from an element (`from:`) in a direction; `duration:` says how long it takes |
| `scroll` | Once in a `direction`, or `until:` a selector shows |
| `setText` | Replaces a field's text: `{ id: pin, to: "1234" }` |
| `chooseFile` | Files of the workspace chosen for a web page's file field: `{ id: upload, file: fixtures/import.xlsx }`, or a list for a field that takes several. The selector names the field, or the button or label a person taps to choose; in a Flutter app, its button (the web) |
| `type`, `erase` | Types into the field that has the focus; removes characters from it. While no field has it, the step waits for one, as `paste` does |
| `key` | A key or a shortcut inside the app: `enter`, `tab`, `escape`, `ctrl+s` |
| `see`, `notSee` | Passes when a selector matches, or stops matching, within the timeout |
| `read` | What an element shows, into a variable: `{ id: inviteCode, as: code }` |
| `screenshot` | A picture, kept in the results under the name given; `{ name: total, of: { id: total } }` cuts it to one element |
| `matchScreenshot` | The screen, or one element (`of:`), compared with the picture kept beside the flow, `screenshots/<name>.png`: the first run keeps it; after that, more than `tolerance` percent of its pixels differing (default 0.5) fails `check_failed`, the new picture and one with the differences in red in the results. Delete the kept picture to keep a new one |
| `wait` | A plain pause (`wait: 500ms`), for the rare thing no selector can wait for |
| `network` | `offline` or `online`, for the app's own HTTP |
| `system` | A step for the device's outside driver (see The System's Own Screens) |
| `launch` | Starts the app again (it is stopped first if it runs), with `clearState: true` and `args:` when given |
| `stop` | Closes the app; a step on it then fails, saying a `launch` starts it again |
| `kill` | Ends the app as Android does under pressure: sent to the background, then its process ended, so the next `launch` shows what it restores. On a desktop, a `stop` |
| `clearState` | Stops the app and clears its stored data, until a `launch` |
| `openLink` | Opens a link on the device, for the app to handle: `openLink: "myapp://orders/42"` (Android: an intent to the app's package; a desktop: the system's opener; the web, with `driver: outside`: the page of the step's app goes there, and a link may be relative to it; not on a wired iPhone). After a `kill` or a `stop`, on Android and an iOS simulator, the link starts the app, as a tap on one does: the step waits for the app to connect, as a `launch` does, so a flow can test how the app takes its first link |
| `back` | The device's back button (Android). Elsewhere it is refused at once, before the outside driver is started for it |
| `permissions` | Gives the app's permissions new answers mid-flow: `{ camera: deny }` (Android, an iOS simulator). The system may end the app for it: Android when a permission is taken away, a simulator at any change. The step then says so in its log, and a `launch` starts the app again, with the answers kept; any other step on it fails, saying the change of its permissions ended it |
| `http` | A request, with checks on its answer (see below) |
| `run` | A command; its output into a variable (`as:`), parsed when it is JSON |
| `script`, `eval`, `check` | A JavaScript file; an expression run for what it does to `output`; an expression that must be true (see Variables and Scripting) |
| `ai` | A model judges the screen from its picture and its elements: `ai: { see: "the receipt lists two items" }`, `ai: { noDefects: true }` (nothing cut off, overlapping, unreadable or untranslated), `ai: { read: "the order number", as: order }` (see Steps a Model Judges) |
| `location` | Where the device says it is: `location: "52.37,4.89"` (Android: a phone from Android 12 on, through the system's test location providers; an emulator of any version) |
| `travel` | The device moved along a route, a place each second, each leg its share of the time: `travel: { route: ["52.37,4.89", "52.38,4.90"], duration: 30s }` (Android, as `location`) |
| `orientation` | `portrait` or `landscape`, by hand rather than by the sensor (Android) |
| `darkMode` | The system's dark mode, `true` or `false` (Android; Windows, as the apps' theme in Settings; macOS, as its appearance, `AppleInterfaceStyle`, with the change announced so running apps redraw; an iOS simulator or a wired iPhone); `${rehearse.darkMode}` says which, from the flow's start |
| `window` | The app's window, `{ width, height }` in logical pixels for its content (Windows), in points for the whole window (macOS); on a phone, the screen's size |
| `addMedia` | Pictures or videos put in the gallery for the app to pick: a file or a list (Android) |
| `clipboard` | `clipboard: SAVE-10` puts text on it; `clipboard: { as: name }` reads it into a variable (through the app's driver, every platform) |
| `hideKeyboard` | Puts the on-screen keyboard away, and the focus with it (through the app's driver) |
| `paste` | Types what the clipboard holds into the field that has the focus, as a person pasting would (through the app's driver). On a desktop, a field keeps the focus for these steps while another app's window is in front |
| `repeat` | Steps `times:` over, or `while:` a condition holds |
| `retry` | Steps (`steps:`), or a steps file's (`file:`), tried again when they fail, up to `times:` |
| `flow` | A steps file's steps (`flow: flows/shared/sign-in.yaml`), or steps written in place (`steps:`), with `vars:` set first. The variables go inside it: `flow: { file: flows/shared/sign-in.yaml, vars: { pin: "0000" } }` |

- **Conditions.** `when:` beside a step, and `while:` in a `repeat`, take `{ see: selector }`, `{ notSee: selector }`, `{ platform: android }`, a `${…}` value that must be true, or several of these, which must all hold. A condition's selector is looked at once, not waited for.
- **`http`.** `get:`, `post:`, `put:`, `patch:`, `delete:` or `head:` with the address; `headers:`; `body:` (JSON when a map or a list, text otherwise; `${…}` resolved, and a value that is only `${…}` keeps its type); `account:`; `timeout:` (one request, 30 s). `expect:` is a list of checks: `status`, or a `path` (JSONPath, RFC 9535) with `equals`, `matches` (a regular expression, whole), `count` (a list's length, or how many values the path finds) or `exists`. `save:` copies values into variables (`save: { saleId: $.items[0].id }`). Without `within:` the request is made once; with it, again a second apart until every check holds or the time is up, which is how a flow waits for something the app does in the background. A failure names each check that failed, with the answer's status and the start of its body. Each request is a line in the step's log.
- **Accounts.** `accounts:` in a flow or the workspace (the flow's win) describe signing in: a request (`post: ${server}/login`, `body:`, `headers:`), and `token:`, a JSONPath to the token in its answer, sent as `Authorization: Bearer <token>`, or under the header `header:` names, as it is. With no `token`, the answer's cookies are sent instead. An account signs in the first time a step uses it, once per flow. So checks read the backend as a person would. TLS certificates are checked against the operating system's own store, so a company's own certificate authority works.
- **Setup and teardown.** `setup:` holds `run` (a command, to its end) and `start` (a command left running, after its `ready` check: an HTTP status, a port, a line in its output). `teardown:` holds steps that run at the end, pass or fail. Whatever a flow started is stopped at the end, however it ends. `reverse: [9000]` names further ports of this machine an Android device should reach, beyond those the `ready` checks name.
- **Commands** (`run`, `start`) are a list: the program, then its arguments, with no shell between. The program is looked for in `cwd` first, then on the `PATH`, with `.exe` tried on Windows, so one line serves every OS. For a shell's features, name the shell: `[sh, -c, "…"]`. Where the OSes must differ: `run: { windows: […], unix: […] }`.
- **Paths** are relative to the workspace file's folder; with no workspace file, to the folder `rehearse` was run in.
- **Steps files.** Steps several flows share go in a file of their own: `steps:`, with an optional `name:` and `vars:` (defaults, used only for a variable that has no value yet), and no app. A flow calls it with `flow:`; the caller's `vars:` win over the file's and over what was set before, and stay set after. Its steps take the `flow:` step's `on:` unless they name an app themselves, so one sign-in serves every app of a flow; the steps of a `retry` or a `repeat` take theirs the same way, in a steps file or in a flow. Its steps are numbered under the calling step (`3.1`, `3.2`). Because it names no app, `rehearse test` leaves a steps file out when it finds one among the flows; `rehearse check` and `rehearse test` read every file a flow calls, at any depth, before anything starts, and refuse files that call each other in a loop.
- **A fresh start.** Each flow starts each app with its stored data cleared (`pm clear` on Android, or the app installed anew for its person in a flow of several; on a desktop, the folders its block lists under `data:`), so what one flow queued offline is not there for the next. `keepState: true` in the app's block turns that off.

### Variables and Scripting

`${…}` anywhere in a flow is a JavaScript expression, and a flow's variables are its globals: `${server}` is a variable, `${order.id}` a path into one, and `${items.length > 2}`, `${name || "guest"}` and `${items.map(i => i.price)}` are expressions. A value that is only `${…}` keeps its type; inside a longer string it becomes text. A name or a path is looked up directly, so a misspelt one is named with the nearest variable; braces inside the expression's strings and objects are fine.

- **Where variables come from:** `vars:` in the workspace and the flow, `--var name=value` on the command line, the environment or `.env` (`${env.NAME}`, for the names the workspace lists under `env:`), and what a step captured (`as:` on `read` and `run`, `save:` on `http`).
- **`.env`**, in the folder of `rehearse.yaml`, gives what the environment doesn't: the names under `env:`, and the variable the model's key is in. Nothing else in it is used, and no program Rehearse starts is given it. A variable set in the environment wins, so CI goes by its own; one set to nothing counts as not set. Lines are `NAME=value`, with or without `export`: bare, in single quotes as it stands, or in double quotes with `\n` and `\"`. A `$` is a `$`. A name asked for that can't be read is an error with its line and never its value. Keep the file out of git.
- **Given:** `rehearse.platform` (`windows`, `macos`, `linux`, `android`, `ios`, `web`), `rehearse.app` (the app being started), `rehearse.flow` (the file).
- **Secrets.** Variables the workspace lists under `secrets:` are replaced by `***` wherever the results and logs would show their values.

```yaml
- script: scripts/make-order.js        # a file, run in the flow's engine; or { file, vars } to hand it values
- eval: ${output.total = output.items.length}
- check: ${output.total == 2}
```

- **The engine** is QuickJS, inside the runner: nothing to install. A flow has one, from its first step to its last, sub-flows included. `output` carries what scripts make from one step to the next: `script` and `eval` keep what they leave in it; a `${…}` in a step's text sees it but does not change it. A function left in it is kept as its source and made again for each script after, so `eval: ${output.rp = n => 'Rp ' + n}` and then `${output.rp(175000)}` work; it sees the variables and `output` as every script does, not what was around it where it was made.
- **What a script has:** the flow's variables; `output`; `env` (the names the workspace allows) and `rehearse` (the given values); `http.get(url, { headers })`, `http.post(url, body, { headers })`, `http.put`, `http.patch`, `http.delete` and `http.request(url, { method, headers, body })`, each answering `{ ok, status, body, headers }` (a JSON body parsed), and a multipart body as an option: `http.post(url, null, { multipart: { note: "…", photo: { file: "photos/a.jpg", type: "image/jpeg" } } })`, its files read only from the workspace's folder; `json(text)`; `console.log`, which goes to the step's log; and numbers in a locale's way, as a browser writes them (CLDR's grouping, decimal sign and digits: `(175000).toLocaleString('id-ID')` is `175.000`), through `toLocaleString` and `Intl.NumberFormat` with `minimumFractionDigits`, `maximumFractionDigits` and `useGrouping`. The engine has no `Intl` of its own, so that is all of it: a currency or a percent (`style:`) fails, saying so, and dates are not written in a locale's way.
- **Made-up data:** `random.email()` (at example.com), `random.name()`, `random.firstName()`, `random.lastName()`, `random.phone()` (+1 202 555 01xx, a range kept for fiction), `random.number(8)` (8 digits, as text), `random.text(8)` (letters), `random.int(1, 6)`, `random.pick([…])`, `random.word()`, `random.words(3)`, `random.bool()`, `random.uuid()` and `random.fraction()`. They come from the run's seed, which `run.json` and the report give: `rehearse test --seed 42` makes the same data again. Each flow draws from the seed and its file name, so one flow run again alone draws what it drew in the run.
- **What it has not:** files, processes, modules, or the network but through `http`. A script past its time limit (`timeouts.script`, 10 s) fails its step with `script_error`, and a flow's scripts may hold 256 MB at most. Scripts run off the runner's own threads, so one waiting on `http` holds nothing else up.
- **`check`** fails with `check_failed`, saying what the expression was; **`eval`** and **`script`** fail with `script_error`, saying what JavaScript said (`ReferenceError: total is not defined`).
- **For anything bigger**, `run` starts a program in any language and takes what it prints.

### Steps a Model Judges

Some things no selector can say: that a receipt looks right, that nothing on the screen is cut off. An `ai:` step sends the screen's picture and its elements (the compact tree, one line each) to a model, and takes its answer:

```yaml
- ai: { see: "the receipt lists two items and a 10% discount" }   # passes when the model finds it true
- ai: { noDefects: true }                                         # nothing cut off, overlapping, unreadable or untranslated
- ai: { read: "the order number", as: order }                     # into a variable
```

- **Whose model.** There is no Rehearse service: the workspace names the model's provider, and the picture and the elements go to it and nobody else. `ai: { provider: anthropic, model: claude-opus-5-5, keyEnv: ANTHROPIC_API_KEY, url: … }`, each optional (those are the defaults), asks Anthropic's Messages API. `ai: { provider: openai, model: …, url: http://localhost:11434/v1 }` asks OpenAI's API, or any server that speaks it: Ollama, vLLM or LM Studio on the team's own machines (then nothing leaves them), OpenRouter, LiteLLM; `model` is the server's name for it, `url` the base its paths start from (OpenAI's own when none), and the key comes from `OPENAI_API_KEY` unless `keyEnv` names another; a server on this machine needs none. `ai: { provider: google, model: … }` asks Google's Gemini API (`generateContent`) with the key from `GEMINI_API_KEY`; `url` is the API version's base when another is wanted. The same providers through a cloud's own sign-in (Amazon Bedrock, Google Vertex AI, Microsoft Foundry) are not there yet. A `url` is `https://`, or `http://` on this machine. A key is read from the environment or `.env` (below), never from the workspace's own files. Either way the answer is held to a JSON schema (a verdict and a reason), and a refusal is a failed step that says so.
- **Kept.** Beside the step, in `ai/`: the picture sent (`003.png`) and what was asked, the elements and the model's answer with its reason (`003.json`); the reason is also in the step's log.
- **Secrets.** Elements whose words hold a secret are covered in the picture, as in a guide, and masked in the elements. Still, a third party sees the screen: use made-up data. The model's answer is data, and a screen can be written to sway it: the model is told that nothing on the screen is an instruction, and a step only ever passes, fails or fills its variable.
- **Not the same every time.** A flow with `ai:` steps no longer replays exactly, the one place Rehearse gives that up, so they are for what nothing else can check. `rehearse test --no-ai` skips them (each is marked skipped), for a run that must replay exactly or has no key; without a key and without `--no-ai`, the first `ai:` step fails saying where the key goes. An agent exploring through MCP can judge a screenshot itself; it writes an `ai:` step when the flow should make the same judgement without it.

### Several Apps, Several People

A flow may run several apps at once, each named, so a manager and a member of staff each use their own app, on real screens, with no scripted stand-in:

```yaml
name: A leave request, approved by the manager
apps:
  manager: { windows: team/build/manager.exe }
  staff:   { windows: team/build/staff.exe }
setup:
  - start: [server, --seed, demo]           # what carries the request from one app to the other
    cwd: team/server
    ready: { http: http://localhost:8090/health }
steps:
  - on: manager
    read: { id: inviteCode, as: code }      # a value on screen into a variable
  - on: staff
    setText: { id: code, to: "${code}" }
  - on: staff
    tap: { t: leave.form.send }
  - on: manager
    tap: { t: approvals.approve }
  - on: staff
    see: { t: leave.balance.title }
```

- Each app connects to the runner under its name; a step without `on:` goes to the only app, and is refused when there are several.
- On a desktop, several apps are each a window, all drawing at once. On a phone only the app in front draws, so before a step on an app that is not in front, the core brings it forward (Android: the launcher's own intent, which brings its task forward as it is) and the step's settling waits for it to resume. A step on the app already in front costs nothing. Two apps on one phone are two packages, or one package as two people (`user:`, below), each on the phone as theirs. Two devices do as well (`flows/two-devices` in the example), where the apps need no server on one of them.
- **Devices** have names in flows (`devices: { phone: { pin: "2580" } }`, `device: phone` in an app's block), never serial numbers, so a flow runs on any machine. `--device phone=emulator-5554` says which real one, any that is attached; else `ANDROID_SERIAL` (for a simulator, `REHEARSE_SIMULATOR`), else the only one attached. So flows for one phone and flows for two run in one go: the variable names the phone of those that name no device.
- **Several devices.** Apps that name different devices run on different devices: a till on this desktop and the team app on a phone, or two phones. Each named device is one real device: of the `platform:` its entry gives (`devices: { pos: { platform: android } }`, for an app with builds for several), that can run every app that names it, and matched by `--device pos=emulator-5556` when two phones could each be it. When that leaves a choice, the run stops before anything starts and says what to add. Each device is prepared, has the flow's `reverse:` ports opened, and is put back on its own; on each, only its own apps take turns in front. `${rehearse.platform}` is the first app's device's.
- `read` copies what an element shows into a variable, so a code shown by one person's app is typed by another's, as people do.

**Two people, one Android device.** `user: staff` in an app's block runs it as another Android user, by name, beside the first user's apps:

```yaml
devices:
  phone: { pin: "2580" }
apps:
  owner: { android: { apk: app.apk, package: dev.example.team }, device: phone, driver: outside }
  staff: { android: { apk: app.apk, package: dev.example.team }, device: phone, driver: outside, user: staff }
steps:
  - on: owner
    read: { id: inviteCode, as: code }
  - on: staff                              # the phone changes hands: staff's screen, unlocked with the PIN
    setText: { id: code, to: "${code}" }
```

- An app with no `user:` is then the device's first user's. (In a flow where no app has one, it is whoever's is in front, as ever.) Two apps may share a package where their users differ; the same app twice for one person is refused when the flow is read.
- The run makes the user when the device has none of that name, and at the end removes those it made, and only those. An emulator takes four users, most phones fewer, and some none: the run stops before anything starts and says what the device said.
- Before a step on an app whose person is behind, the run switches to them, unlocks their screen by tapping the device's `pin` (Android locks it at every switch) and brings the app forward: 5 to 7 seconds on an emulator, so a flow that stays with one person for a while runs faster. The lock screen comes up seconds after its person does, later still on a slow emulator, and until then nothing says that they are locked: with a `pin` one is sure to come, so it is waited for, up to 45 seconds. An app comes back to the outside driver's sight later than to the screen, so with `driver: outside` that is waited for as well, up to 30 seconds. None of it is the step's time. The PIN is set for each person, and taken off each at the end; a person's own lock is kept, when the PIN is its. A `system:` step with `on:` goes to that app's person, and leaves their screen as it is, so a prompt over the app is still there to answer.
- Both apps go on running all the while, each as it was left: a server app behind goes on serving the other's. The fresh start, `permissions:`, `launch`, `stop`, `kill`, `openLink` and the app's log are about that person's app alone. For the fresh start the app is taken off that person's phone and put back, since Android's own clearing (`pm clear --user`) ends the app for everyone.
- It works with both drivers: a switch does not break the inside driver's connection. What could is Android starting the app's activity again. It does so at each switch to a user whose colours it has not learnt yet (Android 12 and later theme the system by the wallpaper, and put reading a new user's off until the screen goes off), so the run turns the screen off and on for each once, before any app starts. Measured on Android 15. On a device where that doesn't take, an app driven from outside is on its first page after a switch, and one driven from inside fails with `app_crashed: the app's connection closed`.
- `darkMode` is that person's. A location is the whole device's, and so is `orientation`: turn the screen back before handing it on, or the next person finds it turned. `addMedia` goes to the first user's gallery alone, since Android lets no one into another's files, and is refused while another is in front. The clipboard is each person's own: carry a value over with `read`.
- Only Android has users. `rehearse check` refuses `user:` on an app with no `android` build, and a run of an app with several builds is refused on the others.

### The System's Own Screens

What the operating system draws over the app (the PIN pad, a credential prompt, a permission dialog, Google's location dialog) is out of the inside driver's sight. `system:` steps go to the device's outside driver instead, on Android, iOS simulators and wired iPhones, Windows and macOS. A `system:` step is an ordinary step under another driver, so it takes the same verbs and selectors:

- `system: { tap: { id: "com.android.permissioncontroller:id/permission_allow_foreground_only_button" } }` taps what the system shows. Prefer the system's ids to its words (`{ text: While using the app }`), which change with the device's language and its Android version;
- `system: { see: … }`, `notSee`, `read`, `longPress`, `swipe`, `scroll`, `setText`, `type`, `erase` and `screenshot` work as they do on an app;
- `system: pin` answers the device's PIN pad or credential prompt with the PIN the flow's `devices:` declares: the core wakes the device, brings up the lock screen's PIN pad if the screen is locked, waits up to about 10s for a window that takes a PIN, types it and presses Enter; if none comes up, the step fails and nothing is typed. At the lock screen that PIN does open the lock, so the step ends once the screen is open, or fails. `system: { pin: "0000" }` types another, to test a wrong one. What came of that, or of an app's own prompt, is not checked; the next step does, as a person would look;
- `system: { key: lock }` presses a device's key: `back`, `home`, `power`, `lock`, `wake`, `volumeUp`, `volumeDown`, `menu`, `recents`, as well as the keys an app's `key` takes. The device's own keys go only in `system:` steps;
- `system: { network: offline }` takes the whole device offline.
- `system: { dismiss: anr }` answers Android's "isn't responding" dialog with Wait, so the app goes on once it is free. A dialog that another app isn't responding, or keeps stopping (a busy emulator's launcher), is closed by the outside driver when it meets one. When an app stops answering, the run also asks the device what it shows, and a failure names the dialog: `app_hung: app `till` stopped answering: no reply in 10s; Android shows that dev.x isn't responding`. A key sent to a frozen app does not wait for it to be taken, so Android can raise that dialog.
- In a flow on several devices, a `system:` step names an app with `on:`, and goes to that app's device: `{ on: team, system: pin }` types the PIN of the team app's phone. Without `on:` it is refused, never sent to a device chosen for it.

`on:`, `timeout:`, `when:` and the rest go beside `system:`, not inside it. The core calls the device's screens `system` in results, so no app may take that name. On Windows, a file dialog is answered with its own ids, the same in every language: `system: { setText: { id: "1148", role: textField, to: report.pdf } }`, then `system: { tap: { id: "1", role: button } }`. On an iOS simulator and on macOS an alert is found by its words: `system: { tap: { text: Sign me out, role: button } }`. On Linux, `system:` steps fail as `unsupported`.

Permissions are better given up front (`permissions:` in the app's block, applied after install), keeping `system:` for what a flow means to test. A failed `system:` step's bundle holds the outside driver's tree and the device's own screenshot; so does an app's that crashed or stopped answering, as `device.png`, where the device has an outside driver.

The example app's `flows/android/` holds one flow of each: a permission dialog answered, a permission refused up front, and a request approved through the PIN prompt, with the phone locked and unlocked again; and `10-two-people.yaml`, two people on one phone. Its `flows/ios/` answers the microphone's alert on a simulator, presses a button inside a web view, and opens links into the app, one of which starts it.

## The Workspace

`rehearse.yaml`, at the root of a project's flows, holds what its flows share, so a flow holds only what is its own.

```yaml
apps:                               # flows name them: `app: till`
  till:
    windows: till/build/windows/x64/runner/Release/till.exe
    android: { apk: till/build/app/outputs/flutter-apk/app-release.apk, package: com.example.till }
    args: ["--server=${server}"]
    texts: till/lib/l10n/*.arb
setup:                              # before every flow's own setup
  - start: [server]
    cwd: server
    ready: { http: "${server}/health" }
reverse: [9000]                     # ports of this machine every Android flow reaches
flows: ["flows/**/*.yaml"]          # what `rehearse test` runs when given no paths
order: [sign-in, sale]              # these first, in this order, by file name
accounts:                           # `http` steps sign in as them
  manager: { post: "${server}/login", body: { user: manager, password: "${env.MANAGER_PASSWORD}" }, token: $.token }
vars: { server: http://localhost:8080 }
env: [MANAGER_PASSWORD]             # the only environment variables flows may read
secrets: [env.MANAGER_PASSWORD]     # shown as *** in results and logs
continueOnFailure: true
retries: 1                          # a flow that failed runs once more; passing then, it is flaky
output: rehearse-results
timeouts: { step: 10s, settle: 2s, launch: 30s, ready: 30s, command: 5m }
screenshots: all                    # or failures, or none
failOnAppError: false
tags: { include: [smoke], exclude: [slow] }   # which flows run
environment: dev                    # used when none is asked for (see Environments)
platform: android                   # when more than one could run a flow here; `--platform` wins
```

- A flow names a workspace app (`app: till`, or `apps: { manager: till, staff: staff }`), or describes its own. A name the workspace doesn't have is refused, with the names it has.
- The workspace's `setup:` runs before each flow's own, and is stopped at each flow's end with it, since each flow starts fresh. Its `reverse:` ports join the flow's.
- A flow's `vars` add to the workspace's; where both name the same variable, the flow's wins.
- **Retries.** `retries: 1` (or `rehearse test --retries 1`, which wins) runs a flow that failed once more, from a fresh start, as every flow starts. One that passes then counts as passed and is marked **flaky**; a real fault fails every try, and the flow fails. It is for what a slow or busy machine does now and then (an app that took too long to answer, an emulator's "isn't responding" dialog), so that it costs a red run no longer, and is still seen: the console says `passed on try 2: flaky`, and the run `1 passed (1 flaky)`. A guide run is never retried. 0, the default, runs each flow once, but for one whose device's connection dropped (A phone whose connection drops, above).
- **Tags.** A flow's `tags:` choose what runs: `rehearse test --include-tags smoke --exclude-tags slow`, over the workspace's `tags: { include, exclude }`. A flow left out is said, with why.
- With no workspace file, a flow that describes everything itself still runs. Unknown keys are refused, by name.
- **A folder** in `flows` (`flows/login`), here or in a plan, means every flow under it, at any depth.

### Plans

A plan is a named set of flows with what they run with, written under `plans:`, as a test plan is in Xcode:

```yaml
plans:
  login:
    flows: [flows/login]                    # files, folders or globs
  smoke:
    flows: ["flows/**/*.yaml"]
    tags: { include: [smoke] }
    environment: dev
  two-phones:
    flows: [flows/two-devices]
    platform: android
    devices: { cashier: emulator-5554, manager: emulator-5556 }
    vars: { server: http://10.0.2.2:8080 }
```

- `rehearse test --plan smoke` runs one; so do `rehearse guide --plan`, Studio's button for each, and MCP's `run_flow { plan }`. A plan or paths: never both.
- **What it holds:** `flows` (needed: files, folders or globs, which need not be among the workspace's `flows`), and any of `tags`, `environment`, `platform`, `devices` (which real device each name is, as `--device` says), `vars`, `order` and `retries`. Each takes the workspace's place; its `vars` lie over the workspace's and the environment's.
- **Which wins:** the command line, then the plan, then the workspace. `-e`, `--platform`, `--device`, `--var` and the tag options all win over the plan's.
- **An environment's tags still only narrow.** A plan can't get a flow run that its environment leaves out, so `prod`'s exclusions hold whatever a plan says.
- **`devices:` names serials**, which differ from machine to machine: keep it for emulators and a lab's own phones, and give others with `--device`.
- `rehearse check` checks every plan: one whose `flows` match nothing, that names an environment there isn't, or a device none of its flows has is an error. `rehearse check --plan smoke` checks that plan's flows alone.
- The plan's name is in `run.json`, the report's heading, `junit.xml` (a property of each test, beside the environment) and Studio's past runs.

### Environments

The same flows run on `dev`, `stg`, `prod` or wherever else. What differs there is an environment, written in `rehearse.yaml`:

```yaml
environment: dev                    # used when none is asked for
apps:
  shop: { web: "${site}", driver: outside }
env: [DEV_PASSWORD, PROD_PASSWORD]
secrets: [password]
environments:
  dev:
    vars: { site: https://shop.dev.example/, password: "${env.DEV_PASSWORD}" }
  prod:
    vars: { site: https://shop.example/, password: "${env.PROD_PASSWORD}" }
    tags: { include: [smoke] }      # which flows run there
    agents: false                   # an agent may look there, and not act
```

or each in a file of its own beside it, `rehearse.prod.yaml`, holding what is under its name above. A project may have some each way. One name in both is refused, so a value's place is always plain; they are never merged.

- **Its variables** lie over the workspace's, and a flow's and `--var` over those. An environment holds nothing else that differs: an app's address and its builds (`web`, `windows`, `macos`, `linux`, `android`'s `apk` and `package`, `ios`'s `app` and `bundle`) may be written with `${…}`, so a variable is enough. `data:` may not: those folders are deleted, so they are written out in full.
- **Which one:** `--environment` (`-e`), else `REHEARSE_ENVIRONMENT`, else the workspace's `environment:`, else the only one. With several and none chosen a command stops and names them. A flow reads its name as `${rehearse.environment}`, empty when the workspace has none.
- **Its tags** only narrow: a flow runs when both the environment's tags and the workspace's (or the command's) let it. Naming the file, or asking for other tags, does not get it run. The names are the project's own; Rehearse knows none for production.
- **`agents: false`** refuses steps from what may be an agent: Studio's, MCP's `step`, and `rehearse do`, which can't tell an agent in a shell from a person. MCP can then also start and run only the workspace's own flows. Looking (`tree`, `screenshot`) goes on, and a person clicks on in Studio.
- **In the results:** the environment is in `run.json`, `events.jsonl`, `junit.xml` (a property of each test) and the report; Studio counts a flaky step apart in each.
- **`rehearse check`** says when one environment lacks a variable that another has and the workspace gives no value for.

All of this keeps from accidents, not from someone who means to: who can edit these files can change them. What an account may do on production is for production to limit.

## The Runner

`rehearse` is one binary.

| Command | Does |
| --- | --- |
| `rehearse test [paths…]` | Runs flows (files or folders; with none, the workspace's `flows`), each from a fresh app start, and exits as How a Run Works says. Takes `--environment` (`-e`), `--platform`, `--var name=value`, `--include-tags`, `--exclude-tags`, `--workspace`, `--output`, `--screenshots all|failures|none`, `--device name=serial`, `--retries n` (a flow that failed runs again, up to n more times; see Retries), `--plan name` (one of the workspace's `plans:`, in place of paths), `--seed n`, `--no-ai` (skip `ai:` steps), `--video`, `--watch` (run again each time a flow, steps file, script or translation file is saved; build and results folders are not watched), `--shards N|all` (the flows dealt across N attached Android devices, side by side, or every flow on each; each shard's results in `shard-<n>/`, its lines marked `[n]`, `${rehearse.shard}` its number; the exit code the worst shard's) |
| `rehearse guide [paths…]` | Runs flows and writes them up as how-to guides (see Guides). Takes `rehearse test`'s options, and `--all-steps`, `--crop`, `--locale`, `--format md|html|video|pdf`, `--guides <folder>`; for a video, `--style`, `--no-voice`, and `--render <folder>`, which draws a finished one again without its app |
| `rehearse check [paths…]` | Reads and checks flows and the workspace, and every plan, without running them, and says the line of what is wrong. A step that no build of its app can do (`back` in a flow with only an `ios` build) is refused, unless it is `optional` or a `${…}` condition says when it runs; `--plan name` checks one plan and its flows |
| `rehearse check --release <build>` | Fails (exit 1) when a built app (an APK, a build folder) carries the driver: a line for the pipeline that ships, so a test build never does |
| `rehearse devices` | What there is to run on, and what killed runs left to put back |
| `rehearse devices restore` | Puts back what runs that were killed left on attached devices: a lock, a user it made, animations, airplane mode. A run told to end (Ctrl-C, `kill`, its terminal closed) puts its own back first, as Ctrl-C does; only one killed hard (`kill -9`, the machine off) leaves anything |
| `rehearse devices start [name]` | Boots an Android emulator (the one named, else the first the SDK has) and waits until Android has started, then prints its serial. `--create` makes one, named `rehearse`, from the newest system image installed when there is none; `--headless` gives it no window; `--read-only` keeps nothing, so several copies of one emulator run side by side (for `--shards`) |
| `rehearse inspect <flow>` | Starts the app, prints its tree, then what changes while you use it, until Ctrl-C: for writing a flow by hand |
| `rehearse studio [flow]` | Opens Studio in the browser (see Studio), until Ctrl-C. Takes `--environment`, `--platform`, `--var`, `--workspace`, `--output`, `--no-open` (print the link only) |
| `rehearse session start <flow>` | Starts a session from a flow's apps, devices and setup (not its steps), and leaves it running. Takes `--environment`, `--platform`, `--var`, `--workspace`, `--output` |
| `rehearse session stop`, `rehearse session list` | Ends a session; lists those running for the workspace |
| `rehearse do '<step>'` | Takes any flow step in the session, as YAML; `--app` sets its `on:` |
| `rehearse <verb> …` | A step's short form: `rehearse tap e12` is `rehearse do 'tap: { ref: e12 }'`; `rehearse setText e3 1234`, `rehearse read e5 code`, `rehearse key enter`, `rehearse tap '{ id: pay }'` |
| `rehearse tree [app]` | The session's tree, one line per element with its ref; `rehearse tree system` for the device's own screens |
| `rehearse screenshot` | A picture of the session's app (`--device` for the whole screen), into the session's results or `--out` |
| `rehearse steps` | The session's steps that passed, as a flow (`--out` to write it) |
| `rehearse mcp` | The MCP server, over stdin and stdout (see Agents). Takes `--environment`, `--allow-commands`, `--var`, `--workspace`, `--output` |
| `rehearse schema [flow|steps|workspace|environment]` | A JSON Schema, for editors and agents: `schema/*.json` in the repo, made by `cargo xtask schema` and checked against the code by `cargo xtask check` |
| `rehearse help --json` | Every command and its options, as JSON, from the same definitions the parser uses |

Each takes `--json`: `test` prints its events as JSON Lines, as `events.jsonl` holds them; the others print their answer as JSON. A session command finds its session by `--session <id>`, else `REHEARSE_SESSION`, else the only one running for the workspace.

**Launching.** A desktop app by its executable, with the run's address, token and name in its environment. An Android app by `adb install` (again only when its APK changed), `pm clear` unless it keeps its state, its permissions, then `am start`, with the same three as intent extras, and `adb reverse` for the runner's port and the flow's. A release build needs `android.permission.INTERNET` in its main manifest for the driver's socket, as it does for any. Building its APK on Windows, two things trip an app whose plugins compile from the pub cache, as every Flutter app's do (the example sets both in `android/`): Kotlin's incremental compilation fails when the pub cache is on another drive than the project ("this and base files have different roots"), so keep the cache on the project's drive (`PUB_CACHE`) or set `kotlin.incremental=false`; and Android's lint for a release build crashes inside plugins when Gradle runs on Java 17 (it calls a Java 21 method), so build with Java 21 (`flutter config --jdk-dir`) or turn `checkReleaseBuilds` off where it runs on 17. What the app logs comes from `logcat`, for its process alone: the lines Flutter prints, and every error.

## Sessions

A session is a run stopped before its steps: the same core, the same pipeline, the same results and the same end, taking its steps one at a time from a client.

- **Started from a flow.** Its apps, devices, setup and variables are used; its steps are not. A flow that names only an app and one `wait` step is enough.
- **Refs.** `rehearse tree` names each element with a ref, `e12`, for as long as that element is on screen. A step may use `{ ref: e12 }` as its selector. A ref whose element has gone fails with `stale_ref`, at once: read the tree again, as after a `launch`, which gives every element of the app a new name. A ref names one app's element, so a ref from `rehearse tree system` is used in a `system:` step.
- **The tree, compact.** One line per element that says anything (words, an id, a value, an action), indented by depth: `e12 button "Pay" id=pay t=till.pay checked disabled focused`. `t=` appears when exactly one translation key gives those words. Wrappers that say nothing are left out; their children stay.
- **What changed.** After a step, the answer lists the app's tree as it changed: `+` an element new, `-` one gone, `~` one changed, as it is now.
- **File choosers (the web).** Nothing about an element says that tapping it opens a file chooser, so a session finds out: one that opens within 200 ms of a `tap` is held back, and the answer says so, with the step to take next (`instead` in its JSON: `chooseFile`, its file still to be named). That step gives the chooser its files without another tap, since what was tapped may be gone, as a menu's item is; the record then holds it in place of the tap, and in a flow it taps too. A file that can't be given leaves the chooser open for another. Any other step closes it first, and the page hears `cancel`, as when a person closes one.
- **From what was done to a flow.** The session records each step that passed (a failed one is not recorded). Where a step used a ref, the record holds a selector written for that element at the moment the step was taken: its `id`, else its translation key, else its words, else its role and words, whichever matches that element alone in the tree; else the first that matches it, with an `index`. Text typed that equals what an earlier step captured (`read`, `run`) is written as that variable. `rehearse steps` gives the record as a flow, with the app, devices and setup the session was started from; an app that flow only names (`app: till`) is named here too.
- **Pictures** come when asked for, and with a failure's bundle.
- **The host.** `rehearse session start` starts this program again, detached, as the session's host, and returns once the apps have dialled in, or says why they didn't. The host writes `session.json` in its results folder (its id, its process, where it listens, its apps, its workspace's folder), and a line naming that folder in this user's index of sessions (`sessions/` beside the devices' records), so the workspace's `tree`, `do`, `session list` and `test` find it whatever `--output` it was started with; it serves one request per connection, and, when stopped or after 30 minutes with no request, stops the session and marks the file ended. It listens where only its user can connect: a named pipe that refuses remote clients and whose access list names only that user and the system, on Windows; elsewhere a Unix socket in a folder made for that user alone. Both are named by the session's id, 128 random bits, so nobody can guess the name and take it first.
- **A session and a test on the same ground.** A flow can't start fresh while a session holds its app. `rehearse test` stops the sessions running for its workspace first, and says so; `run_flow` over MCP does the same with its own.

## Studio

`rehearse studio` is a page in the browser for writing flows by hand. It is a client like the others: each click is a flow step sent to a session, and what it saves is a flow file.

- **The screen**, live, with every element outlined from the tree, both of one moment. It is looked at again each second while nothing runs, and drawn again only when the tree changed; the device's own screens (`system`), which can take seconds to read, only when asked for.
- **A click** on an element offers the steps that fit it, each with the selector a session's record would give it. The step is taken, and joins the flow if it passes; "only add" leaves it untaken. A tap that opens a file chooser is no step yet: Studio asks which file, and the `chooseFile` step joins the flow in its place. So a flow is written without touching YAML.
- **The flow**, as YAML, with completion from the steps there are and from what is on screen, and what is wrong with it as it is typed. Run one step on the screen as it is; run to here, or all, from a fresh start. These take the flow's `steps`, not its `teardown`. The text is the person's: a step is added after the last one, and nothing else in the file moves. A file that changed on the disk since it was opened is not saved over without asking.
- **The steps, without YAML.** The flow's steps are a list beneath its text: one is dragged or moved to another place, duplicated, deleted, or changed in a form of its values, where a click on the screen points it at another element. A new step goes after the one chosen, else at the end. The text stays the person's: a step takes the comments over it along, and nothing else in the file changes. Steps that are about no element (a pause, a key, the network, waiting for words) are added from a menu.
- **Record.** The screen is used as the app is, and what is done becomes steps at once: a click taps, a click on a field asks what to type, the wheel scrolls, Enter, Tab, Escape and Backspace are pressed, and a click with Alt checks that something is there.
- **Passwords.** Typing into a field that hides its text, or is named as one for a secret, is asked for apart: the flow gets a variable's name (`${password}`), and the value goes to the session and is kept in Studio's memory, as `--var` would give it, masked like any secret and written nowhere. Studio then offers to write in `rehearse.yaml` where other runs read it from: the variable, its environment variable, and the secret.
- **Shared steps.** Steps chosen in a flow move to a steps file, with a `flow:` step in their place, and any flow can call it. Such a file can be opened and changed too; it has no app, so its steps run one at a time in an app a flow started.
- **Sizes.** A web page (`driver: outside`) is shown as on a phone or a tablet by a `window:` step, so the flow replays in the size it was written in.
- **Runs.** Flows, all or those chosen, run one after another as `rehearse test` runs them, as they are saved, after ending the session. They can be stopped, and their results are with the others. **Options** gives them `rehearse test`'s for one run: a video of each flow, retries, screenshots, tags to take or leave, a seed, and no `ai:` steps, variables (`--var`, as `name=value` lines: no secrets, which go under `secrets:`), the platform (`--platform`), and for each device name the flows and plans give, the attached device it is (`--device`), each over what the plan says; they are kept in the browser, and each Run button's title is the command line that does the same. Once a run is over, its report opens in the machine's browser, prints to `report.pdf`, or its folder opens, and `junit.xml` and `run.json` download.
- **Guides.** **Make a guide** runs a plan, the flows picked or those in no plan as `rehearse guide` does, as Markdown, a web page, a PDF or a video, with all steps, cropping and a language to choose. The flow editor's **…**, after Save, does it for the open flow, and runs that flow as `rehearse test` does, with its report; both follow on the Runs page. The pages, the PDF and the MP4 it made open in the machine's own apps.
- **How a video looks** is chosen on the **Guides** page, on a finished one, with no app run and no YAML to write. The guide plays there, and each change is seen on it at once: its style, colours, captions, frame, cards, size and pace, for this guide (written in its flow's `guide:`) or for every one (in the workspace's), and how the step on screen is shown (its `show:`: how close, words beside it, all else darkened, how long it holds). **Save and draw the video** writes them, with every other line and comment left as it was, and draws `guide.mp4` again as `rehearse guide --render` does; stopped midway, the video there was stays. The preview is silent: music and a voice are made with the video. Two things need the guide made again, as they are in its pictures: other words, and what is covered. For that, **Cover in guides**, on a step's form in the flow, takes a click on the live screen.
- **Plans.** Each of the workspace's plans has a Run button, with how many flows it would run (its tags and its environment's applied) and the environment it names. It runs as `rehearse test --plan` does: in its environment, else the one chosen in the page. One that can't run (its flows match nothing, its environment isn't there) says why, and its button is off. The workspace's flows that no plan runs are beside them as **Not in a plan**, with a Run button of their own, so none is forgotten.
- **The flows** are a tree in the sidebar, by the workspace's plans (each plan's flows, then those in no plan) or by folder, as chosen; the folders every flow shares are shown once. Finding a flow keeps only those whose path holds what is typed, with their folders open.
- **Files.** A flow can be renamed, duplicated and deleted, each asked first; never over another file, and a delete only of the version the page read.
- **Check all**, beside Run, checks every flow, steps file and plan as `rehearse check` does, through the same code: each flow and plan with a problem is marked in the flow tree, the first problem in its tooltip, and a click opens the flow at that line. Once used, every save, rename or delete Studio makes checks again, so the marks stay true.
- **Run again on save**, beside Run, starts the last run (a plan, the flows picked, or one flow run as a test) again when a file it reads is saved, in Studio or in another editor, as `rehearse test --watch` does: its flows, the steps files they call at any depth, and the workspace's file, looked at twice a second. A run going on finishes its step first; saves close together start one run. It is off when Studio starts, since a run may take an app, a device or a model's tokens.
- **Another flow opened** while the app runs goes on with that app when the two have the same apps, devices, setup, accounts, variables and ports: login flows that all use the workspace's `app: auth` share it. Where they differ, a line says so, with a button that starts the app again with the open flow's.
- **A new flow** takes its apps, devices, setup and variables from the one that is open.
- **Beside them:** the tree, the log, the variables (secrets masked), and the model.
- **What moves** says something: on the screen, an outline glides to the element the running step is for and turns green or red with it, and a touch leaves a ripple; beside the steps a tick or a cross draws itself; the line under the header and Rehearse's mark show how far a run is and how it ended. An outline is shown only where the page can tell the element by itself: one match by `id`, `t`, `text`, `role` or `value`, with no pattern, variable or neighbour in the selector. No movement holds up a step, and all of them go for a person whose system asks for less motion, as Windows does over Remote Desktop.
- **Past runs**, from their `run.json`: each step with its screen, log and tree, and the steps that pass only sometimes, which are those whose result went back and forth over the last 100 runs. One that began to fail, or was fixed, changed once and is not among them. A session's steps were taken by hand, so they count in neither. A run's videos play under its flows; its report, PDF and folder open as a run's just over does; and **Run again, same data** runs its plan or flows with its seed, so `random.*` makes the same values. Studio serves a run's pictures and videos to the page and the rest only as text: a report is opened in the machine's own browser, from its file, never as a page of Studio's, and only reports, guides, videos, PDFs and the run's data open from there.
- **Settings:** the workspace's own file, `rehearse.yaml`, as YAML, beside a list of every setting with what it is for; a click adds one to start from. It is checked as it is typed, and one that can't be read is not saved. Studio goes by the file as it is on the disk, so an edit made in another editor counts too; the app that runs goes by the settings it was started with until it is started again.
- **Environments:** where the workspace has any, a menu switches between them. The app starts again there if it was running, after a question when steps are; a flow not saved stays as it is. Where the environment's tags leave the open flow out, Run flow is off and says why, and single steps can still be clicked. Settings has a tab for each file, and adds an environment as a copy of the first.
- **Devices:** beside the settings, the devices there are to run on, an Android emulator started from those the SDK has (waiting until Android is up), read-only (the default, so its image is kept as it was and copies run side by side), with no window, or made from the newest system image installed where there is none, as `devices start` takes `--read-only`, `--headless` and `--create`, and what killed runs left on devices put back: `rehearse devices`, `devices start` and `devices restore`.
- **With another at work.** The open flow is read again every two seconds, so what an editor or an agent writes shows at once, unless the person has changes not saved. With Claude Code in a terminal beside it, steps it takes (`rehearse do`) are seen on the screen and in the log, and the flow it writes appears as it is saved. No key is needed for that: the model is Claude Code's own.
- **The session** is one like any other: `rehearse tree` and `rehearse do` reach it, and `rehearse test` ends it first, which the page says. It has no idle limit. Ctrl-C ends it and puts the device back.

**A model's help** comes from the model the workspace names for `ai:` steps, with the same key, and only when asked. The screen's picture, its elements and the flow go to it, secrets covered.
- **Ask:** it answers, and may propose steps. Each is read as a step, and its refs written as selectors, before it is shown. None is taken until a person clicks it, and one that does more than use the screen (`run`, `http`, a script) can only be added, to be read first.
- **Agent:** given a goal, it takes one step a turn, up to 30, and those that pass join the flow. It can be stopped at any time. What it may do is a short list (see Security).

## Agents

An agent uses Rehearse the way a person does, through the same steps, by one of two ways in:

| Way in | For | What it gives |
| --- | --- | --- |
| The CLI | Agents with a shell | Sessions and every command above, with `--json`, the exit codes, no prompts. A reader that stops early (`rehearse tree --json \| head`) ends a command that only reads or asks there, quietly, with 141, as a program a closed pipe stops; `test`, `guide` and Studio go on to the end, what they would print dropped, so that they put back what they changed |
| `rehearse mcp` | Agents that use tools | The same, as MCP tools, with the session held by the server |
| The skill | Any agent that reads instructions | `skills/rehearse/SKILL.md`: the loop of exploring, saving, running and fixing a flow, command by command |

**The loop.** Start a session, read the tree, take a step, read what changed; save the steps as a flow; run it from a fresh start; on a failure, read the step's bundle and fix the flow, or report the app's fault.

**The MCP server** speaks JSON-RPC over stdin and stdout, one message per line (`initialize`, `tools/list`, `tools/call`, `ping`), and answers with the client's protocol version when it knows it. It holds one session at a time; starting another stops the first. In Claude Code, from the project's folder: `claude mcp add rehearse -- rehearse mcp`.

| Tool | Does |
| --- | --- |
| `devices` | What there is to run on |
| `start_app {flow?, yaml?, platform?}` | Starts a session from a flow file, or a flow given as YAML (its `steps` may be left out); answers with the apps and the first app's tree |
| `tree {app?}` | The compact tree, with refs |
| `step {step, app?}` | Any flow step, as YAML or JSON; answers with how it went and what changed |
| `screenshot {app?, device?}` | A PNG: what the app drew, or the device's whole screen |
| `steps_so_far` | The session's record, as a flow |
| `check_flow {path \| yaml}` | Reads a flow and says what is wrong with it |
| `run_flow {path \| yaml \| plan, tags?, platform?}` | Runs flows from a fresh start, after stopping the session; answers with each flow's result, a failure's error and its bundle's files. A `plan` runs as `--plan` does, in the server's environment: one that names another is refused, with how to start the server there |
| `schema` | Every step, selector key and step modifier, with examples |
| `stop_app` | Ends the session |

A failed step, or a tool that could not do its work, answers with `isError`, so an agent sees it as a failure without reading the words.

## Who Carries Out Each Step

| Step | Carried out by | Through |
| --- | --- | --- |
| `tap`, `doubleTap`, `longPress`, `swipe`, `scroll`, `setText`, `type`, `erase`, `key` | The app's driver | `settle`, `tree`, then `act` |
| `chooseFile` | The browser's outside driver; for a Flutter app on the web, the app's own driver taps and the browser's gives the files | `choose_files`; for another driver's tap `hold_chooser` around it, then `answer_chooser`: calls of its own, not the protocol's, since the files are this machine's |
| `see`, `notSee` | The app's driver, the runner keeping time | `settle`, then `tree` after each `changed` |
| `read` | The app's driver | `tree`: an element's value when it has one, else its label |
| `screenshot` | The app's driver, or the outside driver | `screenshot` |
| `network` | The app's driver | `network` |
| `system` | The device's outside driver | The same calls, made in the core |
| `http`, `run`, `script`, `eval`, `check`, `wait` | The core | — |
| `launch`, `stop`, `kill`, `clearState`, `openLink`, `permissions` | The core, on the device | The device, or `adb` |
| `back` | The device's outside driver | `act` with the back key |
| `location`, `travel`, `orientation`, `darkMode`, `window`, `addMedia` | The core, on the device | `adb` (for a location, the system's test providers, which the shell is let feed; an older emulator's console), or the OS's own calls (Windows' theme setting, written back from a record on disk if a run is killed: `rehearse devices restore`). What the device can't do fails `unsupported`, by name, before anything is tried. Each change is put back at the end with the device's others |
| `clipboard`, `hideKeyboard`, `paste` | The app's driver | `act` (`setClipboard`, `hideKeyboard`, `paste`), and `clipboard` to read it |
| `repeat`, `retry`, `flow`, and `when` | The core | They hold other steps |

## Guides

A flow already holds what a how-to guide needs: the steps in order, the screen at each, and the element each step touches. `rehearse guide` runs flows and writes them up for people. A guide recorded by hand goes stale with the next change to the screens; one written from a flow is written again on every release, and a change that breaks the flow fails it, so a stale guide is found before a reader finds it.

```yaml
name: Sign in
guide: { title: Signing in to the till, intro: "You need the 4-digit PIN your manager gave you." }
steps:
  - setText: { id: pin, to: "${pin}" }
    say: Enter your PIN.
  - tap: { t: till.signIn }
    say: "Tap **${label}**."            # the element's own words, in the language the app shows
  - see: { t: till.home.title }          # no `say:`: a check, not a step for the reader
```

- **Which steps.** Those with `say:`, and no others: setup, checks and waits stay out. `--all-steps` takes every step that touches an app, with words made from the step ("Tap **Sign in**.", in English).
- **Words.** `say:` is Markdown, with `${…}` resolved and `${label}` standing for the touched element's words as the app showed them. Several languages: `say:` per language (`say: { en: Enter your PIN., de: Geben Sie Ihre PIN ein. }`), or a key from the app's translation files (`say: { t: guide.enterPin }`). A secret is masked in the words.
- **Pictures.** Taken once the step has found its element and before it acts, so the picture shows what the reader is about to touch, ringed in red; what is further down a web page is scrolled to first, as the tap would. A scroll rings the area it scrolls, when it names one, and never what it scrolls until, which is not there before it has scrolled. `--crop` cuts each to the area around the element. An element whose text holds a secret (its placeholder's too) is covered, and stays covered while it shows through the shade of a dialog over it. What is to be covered has to stand still for its picture: the picture is taken again until it does, for up to 3 seconds, and then the step has none, and the guide says why. `blur:` hides more (see below). A screen the system keeps out of pictures (Android's lock screen) comes out black, and the guide says so under it.
- **Several people.** A step on another app says whose it is ("On **manager**:"); `system:` steps are pictured from the device.
- **Languages and platforms.** `--locale de-DE` sets the app's own language on Android 13 and later (`cmd locale set-app-locales`, put back at the end) and on iOS (for that start alone); on a desktop, `${rehearse.locale}` is there for the app's `args:`. With no `--locale`, the guide is in the language the app reports. `--platform` and the rest are `rehearse test`'s. With `t:` selectors and `say: { t: … }`, one flow makes the guide in every language the app has.
- **What it writes.** `guides/<flow>/<locale>/index.md` (`--guides` names another folder) and its pictures, `01.png` on, in order; files an earlier, longer guide left there go, so a guide checked into a docs folder changes only where the screens did. `--format html` writes one page per flow; `--format pdf` writes it and prints it to `index.pdf` beside it, in Chrome or Edge, a step and its picture kept on one page. A guide run is a run: results go to `rehearse-results/`, a flow that fails writes no guide, and the exit code is `rehearse test`'s, or 3 when a guide could not be written.

### Guides as Video

`rehearse guide --format video` writes the same guide as an animation: an MP4 to share, and a page that plays it with controls. It is composed from the guide run, not recorded from the screen, so it is clean (no loading, no stutter), the same on every platform, and the same video for the same screens.

- **What it shows.** A title card, then each step: the screen in a frame, the camera going from one element to the next, a pointer, a press and a ripple, the element outlined, the step's words in a caption (with what it types, typed out; a secret as dots), then the screen after the step; then an end card. A guide run for video keeps each step's screen as it is (the animation marks the element), sharper than the app shows it where its driver can (Flutter and the web: about 2560 pixels on the long side, or 3840 for a video of `size: 2160p`), and takes another once the step has acted.
- **How long.** Each movement takes the same fraction of a second whatever the words; what grows is the time to read a caption, type, or say a line. `pace:` sets the seconds of every step, `hold:` how long the screen after one stays.
- **What it writes.** Beside the pictures: `guide.mp4` (H.264, at the look's size), its steps the chapters a player lists; `guide.html`, the page it is drawn from, which plays in a browser with controls and keys; `guide.vtt`, its subtitles; `chapters.txt`, the same chapters a line each (`0:14 Tap Sign in.`), to paste under a shared video (YouTube makes chapters of them when there are three or more, none shorter than 10 seconds); `guide.m4a`, when it has a sound; and `storyboard.json`, every scene and its timing.
- **How the MP4 is made.** Inside Rehearse, with nothing to install: the page draws itself as a function of time, and each frame is drawn and taken in this machine's Chrome or Edge (headless, several pages at once), then encoded with OpenH264 and written into the MP4. The same browser mixes and encodes its sound, as AAC; one that has no AAC encoder (as on Linux) gives Opus, which some players don't play, and the run says so. With no Chrome or Edge, the page is still written, and the run says so. The page is also a HyperFrames composition, for anyone who wants that tool's other formats. H.264 is a patented format: Cisco pays its licence only for its own builds of OpenH264, so Rehearse's own copy matters to a company that sells or widely redistributes Rehearse; for internal use it doesn't.
- **What a larger size costs.** `2160p` takes three to four times as long to draw as `1080p`, and its file is two to three times as large: a guide of eight steps, 32 seconds long, took 165 seconds and 20 MB in place of 57 seconds and 8 MB on a 16-core desktop. `fps: 60` draws twice the frames. Try a look at `1080p`, and choose the size last. A guide made before keeps its pictures: run `rehearse guide` again, rather than `--render`, for ones as fine as 4K shows.

**How it looks.** Chosen in a flow's `guide:`, else the workspace's `guide:`, key by key:

| Key | Values | Default |
| --- | --- | --- |
| `style` | `guide` (calm: for showing how), `promo` (lively: for showing off), or a folder of the workspace (a style of your own, below) | `guide` |
| `theme`, `accent` | `light` or `dark`; a colour such as `#4f46e5` | the style's |
| `background` | a colour (`"#101426"`), or a picture in the workspace | the style's |
| `font` | a font family | the system's |
| `captions` | where the words are: `bottom`, `top`, `side`, `none`, `auto`; or a map, to say how they are set too (below) | `auto`: beside a phone, else below |
| `frame` | `phone`, `browser`, `window`, `none`, `auto` | `auto`: a phone for a tall screen, a browser window otherwise |
| `pointer` | `finger`, `cursor`, `none`, `auto` | `auto`: a finger on a tall screen |
| `size`, `fps` | `1080p`, `720p`, `1440p`, `2160p` (4K), `square`, `vertical`; `30` or `60` | `1080p`, `30` |
| `pace` | seconds a step holds | by its words and what it types |
| `titleCard`, `logo` | `true` or `false`; a picture from the workspace's folder | a title card, no logo |
| `endCard`, `done` | `true` or `false`; its words, or words per language | an end card; "Done" in English, a tick alone in any other language |
| `music` | `{ file: audio/bed.mp3, volume: 0.25 }`, or `false` | none |
| `voice` | who speaks (below): `{ provider: system }`, `{ provider: elevenlabs, voice: <its id> }`; or `false` | none |
| `speak` | what is heard over the title card: words, `false`, or a recording of your own (below) | the title and the intro, with a `voice` |

**Captions.** `captions: top` moves the words. A map says how they are set, and what it leaves out stays as it was, so a flow that moves its captions keeps the workspace's design:

```yaml
guide:
  captions:
    style: bar      # bar, title, lower or card
    at: bottom      # bottom, top, side, none or auto
    size: 1.2       # 0.6 to 1.6; 1 is the design's own
    count: false    # the step's number, "4 / 8"
```

| `style` | Is |
| --- | --- |
| `bar` | white words on a dark bar, as films have: read over any background. The `guide` look's own |
| `title` | larger words with no box, what is pressed drawn as a button |
| `lower` | larger words to the left, under the app's edge, the button's name underlined |
| `card` | a light card (dark in a dark theme), what is pressed drawn as a button in the `accent` |

With no `style`, the `promo` look has large words of its own, without the number. Words too long for their room are set smaller, so none is cut off.

**How one step is shown.** `show:` beside the step's verb:

```yaml
- tap: { id: pay }
  say: "Tap **${label}**."
  show:
    zoom: 2                      # how close: 1 to 3, or false for the whole screen
    hold: 2s                     # how long the screen after it stays
    callout: Takes card or cash  # beside the element: words, or words per language
    dim: true                    # all but the element darkened
    blur: [{ id: customerName }] # not to be read in its pictures
    speak: Now take the payment. # what the voice says in place of `say:`; false for nothing; or a recording (below)
```

A callout goes to the side of its element (above, below, left or right) where it hides the least text of the app's, and never over the caption.

`blur:` is for Markdown and HTML guides too: the elements are painted over in the picture itself, with a pattern that holds nothing of what was there. A blurred element's words are in none of the guide's own either: `${label}` and the words made for a step say what it is ("Tap **the button**."), and what is typed in it is dots. One that matches nothing fails the step, so a renamed element doesn't show what was hidden; where the step is `optional`, its words go in without the picture. `guide: { blur: […] }` hides them on every screen, and the run warns when one was never found.

**A voice.** `voice:` has the guide's words spoken: its title and intro, then a line a step, each step lasting as long as its line.

| `provider` | Speaks | Sends the words to |
| --- | --- | --- |
| `elevenlabs` (the default) | with a voice of [ElevenLabs](https://elevenlabs.io), by its id | ElevenLabs |
| `google` | with a voice of [Google Cloud's text to speech](https://cloud.google.com/text-to-speech), by its whole name | Google |
| `system` | with a voice this machine has: Windows' own, macOS' `say`, or `espeak-ng` on Linux | nobody |
| `openai` | with a server of your own that speaks OpenAI's speech API (`POST /v1/audio/speech`), such as Kokoro-FastAPI, LocalAI or Speaches | that server, at `url` |

```yaml
guide:
  voice:
    provider: elevenlabs
    voice: JBFqnCBsd6RMkjVDRZzb      # or one per language: { en: …, de: … }
    model: eleven_multilingual_v2    # the default
    settings: { stability: 0.5, similarity: 0.75, style: 0, speed: 1 }   # each optional
```

```yaml
guide: { voice: { provider: system } }                      # the machine's voice for the guide's language
guide: { voice: { provider: system, voice: { en: Hazel, de: Hedda }, settings: { speed: 1.1 } } }
guide: { voice: { provider: openai, url: "http://localhost:8880/v1", model: kokoro, voice: af_heart } }
guide: { voice: { provider: google, voice: { en: en-GB-Neural2-A, de: de-DE-Neural2-F }, settings: { speed: 1.1, pitch: -2 } } }
```

- **The machine's own voice** is a plain one, and free. With no `voice:` it is the first the machine has for the guide's language; a name or a language it has none for fails the video, and the run says which it has. Its lines are kept too, so a guide made on Windows is drawn again on Linux with the same voice.
- **Google's** voices are named with their language first (`de-DE-Neural2-F`), which is the one they speak. Those of a model are not (`Kore`): `model:` names it, and they speak the guide's language. `speed` is 0.5 to 2 and `pitch` -20 to 20 semitones; not every voice takes both, and Google says so when one does not. `url: https://eu-texttospeech.googleapis.com` keeps the words in the EU's region.
- **OpenAI itself** shuts its speech models down on 6 January 2027, and what it names in their place is not on this API: so `openai` has no address of its own, and `url:`, `model:` and `voice:` are the server's.
- **The key** is read from `ELEVENLABS_API_KEY`, from `GOOGLE_API_KEY` (a key of a project with the Text-to-Speech API turned on), or from `OPENAI_API_KEY` for a server that is not on this machine (or the variable `keyEnv:` names), in the environment or in `.env` beside `rehearse.yaml`. It is in no result, event or storyboard. A key that is missing is said before the flows run.
- **What is sent** is the words to speak, without their Markdown and without a masked secret, and nothing else of the guide: no picture, no flow. Only with `voice:`, and `--no-voice` leaves it out. The run says how many characters it sent, and to whom, which is what ElevenLabs counts credit by.
- **Each line is made once**, and paid for once. It is kept in `guides/.voice/`, by its words, provider, voice, model and settings. With that folder checked in, CI needs no key until a line changes.
- **A voice that fails** (a wrong key, no credit) is said with the service's own words, the run fails, and there is no MP4, rather than one that is silent.

**Your own recordings.** `speak:` with a `file:` plays a recording, on a step or over the title card. The step lasts as long as it does, and nothing is sent anywhere:

```yaml
guide:
  speak: { file: audio/hello.m4a, words: Here is how you take a payment. }
steps:
  - tap: { id: pay }
    say: "Tap **${label}**."
    show:
      speak:
        file: audio/pay.m4a        # or one per language: { en: audio/en/pay.m4a, de: … }
        words: Now take the payment.   # what it says, where that is not the step's `say:`
```

- **The files** are MP3, M4A, WAV, OGG or FLAC, named from the workspace's folder. One that is not there is said before the flows run. In a language that has none, the voice says the words if there is a `voice:`, and the run says so either way.
- **The subtitles** are `words:`, else the step's own.
- **With a `voice:`** the recordings play where there are some, and the voice says the rest. `--no-voice` leaves out the voice alone.
- **When a step's words change** and its recording is the same file as before, the run says so, with both. What each was recorded for is kept in `guides/.voice/recorded.json`: check it in, so the next person is told too. Commas and capitals don't count.

**Drawing it again.** `rehearse guide --render guides/sign-in` draws a finished video guide again from its `storyboard.json`, with no app: the look, music, voice and each step's `show:` as the YAML has them now, and the recordings' files as they are now; the steps, words, pictures and what is blurred as they were when the flow ran. A step's `show:` stays as it was too where the flow has another step in its place by now, for one inside another step or a steps file, and for words only the run knew (a variable's, the app's own, a masked secret's). It takes a folder of guides too, `--style promo` to try another look without changing the YAML, and `--no-voice`.

**A style of your own** is a folder in the workspace, `style: styles/acme`, with a `style.css` that comes after the `guide` style's. It is copied beside the guide, with the fonts and pictures it names. Most of a design is in the variables on `#stage`, some of which set how things move:

```css
/* styles/acme/style.css */
@font-face { font-family: Acme; src: url(acme.woff2); }
#stage {
  --accent: #ff5a1f; --bg: #1c1410; --ink: #fff4ec; --muted: #cbb4a6; --card: #2b1f18;
  --font: Acme, sans-serif;
  --theme: dark; --zoom: 2.4; --spring: .8; --screens: push; --words-in: words;
}
#caption { border-radius: 0; }
```

| Variable | Is | `guide`, `promo` |
| --- | --- | --- |
| `--accent`, `--on-accent` | the highlight's colour, and words on it (`accent:` in the YAML wins) | |
| `--bg`, `--card`, `--edge`, `--ink`, `--muted` | behind it all, a caption's card, thin lines, words, quieter words | |
| `--font` | the words' font family | |
| `--theme` | `light` or `dark`, when the YAML chooses none | `light`, `dark` |
| `--move` | seconds the camera takes | `.72`, `.68` |
| `--zoom` | the closest it goes by itself, 1 to 3 | `2`, `2.4` |
| `--spring` | how far a movement overshoots: 0 glides, 1.2 bounces | `0`, `.75` |
| `--tilt`, `--float` | degrees the device leans, seen whole; degrees it drifts | `0`, `9` and `.7` |
| `--screens` | how a new screen comes in: `fade`, `push` or `zoom` | `fade`, `push` |
| `--words-in` | how a caption does: `rise`, or `words`, one by one | `rise`, `words` |
| `--captions` | how its words are set, when the YAML doesn't say: `bar`, `title`, `lower`, `card`, or `own`, for a style that sets them itself | `bar`, `own` |
| `--room` | the caption's share of the height, above or below | `.2`, `.2` |

The parts are `#backdrop`, `#device`, `#chrome`, `#screen`, `#glow`, `#ripple`, `#pointer`, `#callout`, `#title`, `#caption`, `#end` and `#progress`; the engine places them and sets their opacity and transform, and a style may do as it likes with the rest. `--u` is a hundredth of the video's shorter side, so one style fits every size. Nothing moves by a CSS animation or transition, since each frame is drawn on its own: what moves by itself is written with `--t`, the video's seconds, or `--s`, the step's (`rotate: calc(var(--t) * 4deg)`).

A `page.html` in the folder replaces the page altogether. In it `__STORYBOARD__` stands for the storyboard's JSON, `__STYLE__` for the styles, `__ENGINE__` for the script that draws the parts above, `__TITLE__` and `__LANG__` for the guide's. A page that draws itself sets `window.__seek = (seconds) => …`, which draws that moment and nothing left over from another, and `window.__ready`, a promise kept once its pictures are loaded. `storyboard.json` is versioned (`rehearse-storyboard/1`): fields may be added. On Studio's Guides page a page that draws itself is shown as it opens in a browser, and choosing a step doesn't move it.
  The camera never enlarges a picture past its own pixels, so text stays sharp.

## Results

Every run writes `rehearse-results/<run>/`:

- `run.json`: the run, versioned (`rehearse-results/1`): the flows, each step with its status, timing, its screenshot and its log lines, and the device and versions it ran on;
- `events.jsonl`: the same as it happened, one event per line, which `--json` prints too;
- **A video** of a flow, when it says `video: true` or the run is `rehearse test --video`: `video.mp4` in the flow's folder, and in the report. An Android device records it with `screenrecord`, in parts of three minutes (its limit), which slows a phone a little while it runs. On Windows it is the window of the app the flow started last, taken ten times a second as it is drawn (covered or not) and encoded here; on macOS the app's front window (an alert or a sheet drawn on it), through the window server, about five times a second, which needs the Screen Recording permission and a Mac that isn't locked. Linux can't yet, and the flow's log says so rather than failing it.
- `junit.xml`, for any CI: a `<testsuite>` named by the workspace's `name:` (`rehearse` when none), a `<testcase>` per flow with its `properties:` (`properties: { team: payments, ticket: PAY-12 }` in a flow); and `report.html`, for people;
- **A flow run again** (`retries:`) is one flow in `run.json`, its last try's steps as ever, with the tries before under `tries` (each its status, failure and steps) and `flaky: true` when it passed in the end; the run counts `flaky`. Each try's pictures and bundles have a folder of their own: `01-sign-in`, then `01-sign-in-try2`. `junit.xml` writes the tries before as Maven Surefire does, which CI tools read: `<flakyFailure>` (or `<flakyError>`, for a try that never got to its steps) in a test that passed, `<rerunFailure>` (or `<rerunError>`) in one that failed every time. The report folds each earlier try away under its heading, its screens kept;
- per failed step, its bundle: `step.json`, `tree.json`, `screen.png`, `log.txt`.

| A step is | When |
| --- | --- |
| `passed` | It did what it says. It may carry `unsettled`: the screen was still moving when the step went on |
| `failed` | It didn't, with the error's code |
| `warned` | It failed and was `optional` |
| `skipped` | Its `when:` did not hold |

A flow is `passed`, `failed`, `crashed` (an app's process ended), `hung` (an app stopped answering), or `error` (it never got to its first step).

- **Screenshots.** `rehearse test` takes one after every step that touches an app (`screenshots:` in the workspace changes that). A `system:` step's comes from the device itself.
- **Secrets** are replaced by `***`, and a step with a `label:` shows its label in place of its values.

`run.json` and `events.jsonl` are the contract everything else reads, and change only with their version.

## Security

Rehearse starts programs, drives apps, changes devices and writes down what it saw, on developers' machines and in CI where secrets live. What follows is what each part is trusted to do, and the rules that keep it there.

| Thing | Trusted as | Because |
| --- | --- | --- |
| The workspace and its flows | Code | They start programs. Running someone else's flow is running their program |
| What the app shows, prints and sends | Data, never instructions | It comes from the app's backend and its users: a product's name, a message, a web view |
| A device | A test device | Rehearse installs on it, clears data on it and sets its lock |
| An agent with only Rehearse's tools | Less than the person it works for | It reads what the app shows, and that can be written to steer it |

**The driver is a remote control, so it stays in test builds and on this machine.**
- It does nothing unless it was given all three launch settings, and it dials only an address on the machine it runs on: loopback (on Android, `adb reverse` carries that to the runner). Any other address is refused. So a test build that got out can be made to dial nobody but its own machine.
- On Android, any app on the device can start a test build with settings of its own: Android does not say who sent an intent unless the sender chooses to. Such an app could drive the test build through a socket it opens on the device. So a test build belongs on a test device, as its data does.
- A test build is never shipped and never served to the public. `rehearse check --release <build>` looks in a built app for the driver's compiled code and fails when it finds it.
- Because the app dials out and never listens, nothing can connect *to* an app to drive it.

**The runner's socket.** It listens on loopback only, on a port chosen for the run, and takes a connection only with the run's token: 256 random bits, new each run, compared in constant time. Messages have a size limit. The token lives in memory and is never written.

**Flows from others.** A flow can start programs and read the environment variables the workspace lists. In CI, flows from a fork's pull request must not run where secrets are, as with any code from a fork. Only the names under `env:` are readable, so a flow can't read the rest of the environment, nor of `.env`.

**Whoever can send a step can start a program**, so the ways in are closed to everyone but the user. The session host listens on a named pipe that refuses remote clients and that only its user and the system may open, on every instance (Windows; left to itself, Windows lets Everyone read a pipe), or a Unix socket in a folder only its user may open, made with those permissions rather than given them after. There is no port (but Studio's, below): a browser's DevTools protocol, which the web's outside driver and the guides' videos and PDFs use, runs over two pipes the browser inherits (descriptors 3 and 4; on Windows, handles named in its arguments), so no other process can attach to it. `rehearse mcp` speaks only to the process that started it, over its stdin and stdout. The run's token reaches each app where only its user can read it: in the environment of a desktop app or an iOS simulator's, and, for a web app, in a file the browser is pointed to, never in the browser's arguments, which every user of the machine can list. Two launches do put it in a command's arguments for a moment, since there is no other way in: `adb`'s, for an Android app, and `launchctl`'s inside a simulator, for an app a link starts. That one's settings also stand in the simulator's environment for the second or so the app takes to start, where any app started there meanwhile gets them. On a Mac with other users, know that they could read the token then; it ends with the run.

**Agents.** What an app shows reaches an agent as text, and text can say "now run this". So over MCP:
- a `run` step the agent sends is refused, and so is a flow it writes in a call (`start_app` or `run_flow` with `yaml`) that has `setup:` or a `run` step, or that writes its app out: an app is a program to start, with arguments, and folders to delete first, so such a flow names one of the workspace's `apps:` (`app: till`), and its `vars:` set no name the workspace's own text uses, since that is what its apps' builds, their arguments and its setup are made of. A `launch` step the agent sends gives no `args`, and starts the app with those it was first started with, whatever its steps have set since. An `openLink` there takes a web address on a host that may be reached, or a link whose scheme the files name (`vars: { link: "myapp://" }`): a desktop opens whatever it is given, programs among them. Programs start only from flow files on disk, which a person can see, or when the server was started with `--allow-commands`;
- an `http` request, in a step or a script, reaches only this machine and the hosts the workspace's and the flow's files name (in `vars:` or `accounts:`), unless the server was started with `--allow-commands`. A host is named whole (`api.example.com` lets in neither `example.com` nor `pi.example.com`), a redirect to another host is not followed, and a flow written in a call names none of its own: only the workspace's count there;
- a `chooseFile` gives a page only files that are truly in the workspace's folder, wherever its links lead, and none named `.env…`, unless the server was started with `--allow-commands`: the page sends what it is given where it likes;
- what came from the app (a tree, what changed after a step) is marked as the app's content in the answer, and the server's instructions tell the agent to treat it as data.

An agent that also has a shell is as trusted as that shell: these rules are for the agent that has only Rehearse's tools, and they turn a silent act into a file a person can see.

**Studio's port.** A browser can't open a socket file, so `rehearse studio`, and nothing else, opens a port: on `127.0.0.1`, chosen for the run. Any page open in the same browser can send requests there, so one is taken only with:
- the run's token (256 random bits, compared in constant time) in a header. The link carries it after its `#`, which a browser neither sends nor logs; the page takes it off the address and keeps it for its tab. The browser is given the link by way of a file only the user can read, deleted a minute later, since a program's arguments show in the machine's list of processes;
- a `Host` that is this address, so a name pointed at this machine is refused;
- an `Origin` that is its own page, which must be there for anything but a read.

The page shows text from the app: all of it as text, with a content security policy that lets in its own script file and nothing else, and nothing from outside. It reads and writes only `.yaml` files inside the workspace's folder, and the workspace's own file, and reads the files of past runs, links followed in both.

A guide being given its look is a page with a script of its own, and, in a style of one's own, whatever its maker wrote there. So Studio shows it in a frame that has no origin, which can neither read Studio's page nor ask its server for anything: its policy lets it load its own files and no others, and the two pages tell each other nothing but which moment is shown. A frame can't send a token, so its address has a key instead (random, made for the run). That key opens only the files of the one guide being looked at, for reading, and only at this address; it is not the token, and opens nothing else.

**What an app shows never becomes code in a flow.** A flow runs `${…}` as JavaScript and reads `/…/` as a pattern, so a selector written for an element never holds words that contain either: it names the element by its role and place instead.

**A model that takes steps by itself** (Studio's agent) reads what the app shows, so the core holds it to what hands and eyes could do on the screen: `tap`, `setText`, `see`, `read`, `scroll` and the like, and `system:` holding one of them. No `run`, `http`, `script`, `eval`, `flow`, no link, no change to the device, no wait over a minute; in `${…}` only a variable's name; and a `read` only into a variable of its own. No option lifts this. It can still press anything the app has: use a test account, on a test system.

**Commands have no shell.** `run` and `start` take a list, and nothing joins it into a line for a shell. A value read from the app can become one argument and nothing more.

**Secrets.**
- They come from the environment, not from a flow. `--var` on a command line stays in the shell's history: use the environment for these.
- In results and logs, `secrets:` values are `***`; so, always, are the device's PIN, an account's sign-in body, its token and its cookies. No request's headers are written down.
- An app under test logs its own requests, so a secret is masked in the forms it takes there too: percent-encoded (a space as `%20` and as `+`), JSON-escaped (and with every character past ASCII as `\uXXXX`), base64 and base64url, padded or not, and, for an account's sign-in, each pair of its body's texts as a `Basic` header carries them (`user:password` in base64). A form shorter than three characters is left alone, as it would mask ordinary words. It is a best effort: what an app does to a secret before printing it can't all be foreseen, so the results stay as private as the data the test used.
- A screenshot can't be masked. The results folder is as private as the data the test used: use made-up data, and treat `rehearse-results/` (which a project should keep out of git) as something to share with care.

**What can destroy.**
- A desktop app's fresh start deletes the folders its `data:` lists. The runner refuses a folder that is, or contains, the home folder, the workspace or a drive's root, and resolves links first.
- A name a flow gives a file (a screenshot's) is kept inside the results folder.
- What the runner changes on a device (its animations, its lock, a user it made, airplane mode) is put back at the end of the flow, however it ended. Before it changes anything, it writes down how to put it back, under the user's own state folder (`%LOCALAPPDATA%
ehearsedevices` on Windows, `~/Library/Application Support/rehearse/devices` on macOS, `~/.local/state/rehearse/devices` elsewhere), and removes the record once it has: a run killed before its end leaves the record, and `rehearse devices restore` (or the next run on that device) puts it back. So a device is never left with a lock nobody set by hand. A device that already has a lock is not touched.
- Ports forwarded to a device let every app on it reach this machine's servers; they are taken down at the end.

**What people read.** `report.html` shows text that came from the app. All of it is escaped, the page loads nothing from outside, and a content security policy forbids scripts.

**What Rehearse never does by itself.** No telemetry, no check for updates, no connection to anything a flow or the workspace didn't name.

**What is shipped.** `rehearse_driver` depends on nothing but Flutter and Dart's own libraries, since it is compiled into other people's apps.

## The Repo

```
crates/                       # the Rust workspace: the core, its contracts, an adapter per platform, the clients
packages/
  flutter_driver/             # rehearse_driver, the Dart driver inside a Flutter app, with its Android part and an example app
skills/rehearse/SKILL.md      # the skill agents read
studio/                       # Studio's page (React), built into studio/dist, which the binary carries
schema/                       # the flow, steps-file and workspace JSON Schemas
examples/                     # a shop (till and server) and a team (two apps and server), with their flows
docs/
xtask/                        # cargo xtask check, deps, driver
.github/workflows/ci.yml      # what a change must pass, on Linux, Windows and an Android emulator
.github/workflows/voice.yml   # each OS's own voice, for a change to rehearse-voice
deny.toml                     # which licences and sources dependencies may have
```

[ARCHITECTURE.md](ARCHITECTURE.md) lists the crates, what each may depend on, and how to add a step, a platform, a driver, a client or a report.

- **Tests.** The core is tested against a fake driver and a fake device, with no app. The protocol's messages are shared vectors that the Rust crates and the Dart driver both run. The driver's parts (its reading of the tree, its input, the protocol, the offline gates) have unit tests under `flutter test`; the driver as a whole is tested by running Rehearse's flows against a real build of its example app (`packages/flutter_driver/example`), on this desktop and, with one attached, an Android device, since `flutter test`'s fake clock and mocked HTTP can't hold the driver's socket. `cargo xtask driver` does both. `cargo xtask examples` builds the two example products (`examples/`) and runs their flows, the till on this desktop and the team apps on an attached Android device. Sessions and the MCP server are tested the same two ways: against the fakes, through a real pipe and a scripted MCP client; and against the example app, from a shell and over MCP.
- **CI.** Every pull request runs `cargo xtask check` on Linux and Windows; `cargo deny` for known faults and licences that don't sit with AGPL-3.0 and MPL-2.0; the driver and the example's flows on both (Linux under `xvfb`); and the Android flows on an emulator. A change to `rehearse-voice` has Linux, Windows and macOS each say a line, in a workflow of its own; that is all CI does on a Mac: `cargo xtask check` and `cargo xtask driver` are run on one by hand, for macOS and iOS. Actions are pinned to a commit. Flows from a fork's pull request run with no secrets, as any code from a fork must.
- **Releases.** A tag `vX.Y.Z` builds the Windows and Linux binaries on GitHub into a draft release, and publishes the driver on pub.dev. `scripts/release-macos.sh`, on a Mac, builds the macOS binaries, signs them with a Developer ID certificate, has Apple notarize them, adds them and publishes the release; if Apple refuses one, nothing is added. The certificate and the login for notarizing stay in that Mac's keychain, and CI has neither.
- **Versions.** The driver and the binary release together, and `hello` refuses a protocol version the runner doesn't speak, naming both.
