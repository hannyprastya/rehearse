# Rehearse: design

Rehearse runs an app through flows, steps written in YAML, and checks what it shows and what its backend recorded. Its first driver sits inside a Flutter app's test build, so one flow runs the same on Windows, macOS, Linux, Android, iOS and the web. Claude Code and other agents use it through an MCP server: an agent explores the running app, writes the flow, and the flow then replays with no agent in the loop, in CI or on a laptop.

Status: design, before v0.1. Licence: AGPL-3.0 for the runner, CLI and MCP server; MPL-2.0 for the Dart driver (see the README).

## Why

- **Desktop.** Flutter apps run on Windows, macOS and Linux as well as phones, and the tools that drive apps from outside mostly stop at phones. Flutter's own `integration_test` reaches desktops, but its tests are Dart compiled into the app, rebuilt on each change, and no agent can poke at the app between steps.
- **Agents.** An agent writing a UI test today guesses at the screen. Rehearse gives it the app's element tree and a screenshot whenever it asks, and the same steps the flow will make, so what it writes is what it saw work.
- **The whole job.** A sale at a till is only done when the server holds it. Flows start the backend, seed it, drive the app, and check the backend's API in the same file.
- **Several people, real screens.** Many journeys take two people: one asks, another approves on their own device, sometimes through the device's own PIN prompt. Tests that script one side away miss the part most likely to break, and tools that find buttons by their words break when the words change. Rehearse runs several apps in one flow, finds what the app shows by stable ids or translation keys, and drives the system's own screens too.

What it costs: the app is built with the driver in it, so Rehearse tests a test build, where a tool that drives apps from outside tests any installed app, a release build included. Apps not built with Flutter wait for the outside drivers (see Drivers).

## Versions

| Version | Brings |
| --- | --- |
| v0.1 | Flutter apps on Windows, macOS, Linux and Android. Everything in this document that names no later version. |
| v0.2 | iOS simulators and the web. Random data, the device steps (location, orientation, dark mode, media, clipboard), video, comparing screenshots, watch mode, starting emulators, sharding. |
| v0.3 | Steps a model judges (`ai:`), and Studio, the page for writing flows by clicking. |
| Later | Apps not built with Flutter, through outside drivers. The system's own screens on desktops. Real iOS devices. |
| Not planned | A hosted service: devices in a cloud, a dashboard of a team's runs, pull-request checks and notifications. CI runs Rehearse itself and reads its `junit.xml`. |

## The Parts

```
 who asks                        the core                         who touches the app
 ────────                        ────────                         ───────────────────
 rehearse test    ─┐                                        ┌─ inside driver: rehearse_driver, in the
 rehearse mcp     ─┤   steps    ┌────────────────┐   calls  │  Flutter app. It dials the core:
 rehearse do …    ─┼──────────► │ rehearse-core  │ ◄──────► ┤  JSON-RPC over a WebSocket.
 rehearse studio  ─┘            └───┬────────┬───┘          └─ outside driver: the system's own tree
                                    │        │                 and input (Android: UIAutomator, adb).
        setup and teardown commands,│        │results: run.json, events.jsonl,
        http checks, scripts        │        │junit.xml, report.html, a bundle per failure
```

| Part | Language | Published as |
| --- | --- | --- |
| Driver | Dart | `rehearse_driver` on pub.dev, under MPL-2.0 |
| Core, CLI, MCP server | Rust | crate `rehearse-cli` (command `rehearse`), and a binary per OS on GitHub Releases, under AGPL-3.0 |
| Flow and workspace schemas | JSON Schema | `schema/flow.schema.json`, `schema/workspace.schema.json`, for editors and agents |
| Results schema | JSON Schema | `schema/results.schema.json` |
| Studio (v0.3) | A web page | Inside the same binary: `rehearse studio` |

**One core.** For one run or one session, the core owns everything: the socket the drivers dial, every process it started (in one Job Object on Windows, one process group elsewhere, so they end with it), the devices, the drivers, the variables and the JavaScript engine, the record of the steps taken, and the results on disk.

**Four clients, one vocabulary.** Each client sends the core the same thing, a flow's step, and none has a verb of its own:

| Client | Where the core runs | Sends steps as |
| --- | --- | --- |
| `rehearse test` | In the same process | The steps of a flow file |
| `rehearse mcp` | In the same process, for as long as the agent's session lasts | The `step` tool |
| `rehearse do`, and its short forms | In a session host, a process `rehearse session start` leaves running | One step per command |
| `rehearse studio` (v0.3) | In a session host | One step per click |

## How a Run Works

What `rehearse test flows/sale.yaml` does, in order. A session does the same up to step 7, then takes its steps one at a time from its client.

1. **Read.** The workspace file (`rehearse.yaml`), then the flow, are read and checked against their schemas. A flow that fails says which line and why, and nothing starts.
2. **Choose where.** The platform is `--platform`, else the workspace's `platform:`, else the one the flow's apps all have a build for on this machine and its devices; when that leaves more than one (a desktop build, and a phone attached), the run stops before anything starts, names the flows and the platforms, and asks for one: exit 2. It never guesses. Each device a flow names (`device: phone`) is matched to a real one: by `--device phone=emulator-5554`, else the only one of that kind.
3. **Prepare the device** (Android): animations off, the screen lock the flow declares (`devices: { phone: { pin: "2580" } }`), and later the keyboard's suggestions off. The core writes down what it changed and puts it back at the end, however the flow ended: the lock taken off, airplane mode off if a step turned it on. A device that already has a lock is left alone, and the run stops unless the flow's PIN is that lock's. Today a flow's apps share one device.
4. **Install, clear, permit.** Each app is installed, its stored data cleared, and the permissions its block lists given their answer: `allow` (granted, so the app is never asked), `deny` (refused as a person's final no, so asking shows nothing) or `ask` (not granted, so the system's dialog shows). Names are short (`camera`, `microphone`, `location`, `notifications`, `contacts`, `calendar`, `photos`, `phone`, `sms`, `bluetooth`, `backgroundLocation`) or Android's own (`android.permission.CAMERA`).
5. **Setup.** The flow's `setup:` commands run in order: `run` to its end, `start` until its `ready` check passes with the process still alive. On Android, the ports that `ready` checks and `reverse:` name are forwarded from the device to this machine (`adb reverse`), so `localhost:8080` inside the app reaches the server started here.
6. **Listen and launch.** The core opens a WebSocket on a free local port and makes a token for this run, then starts each app, handing it the address, the token and the app's name as it starts (see The Flutter Driver).
7. **Dial in.** Each app's driver connects, giving the token and its name in the request that opens the socket. The core refuses a wrong token, an unknown name, or a name already connected. It then calls `hello`, and learns the driver's version, the protocol versions it speaks, the platform, the language the app is showing, the screen's size, and what this driver can do. An app that hasn't dialled in within 30 seconds fails the flow, saying: the app started but did not connect; is this the build whose entry is `main_rehearse.dart`?
8. **Each step.**
   - *Route.* `on:` names the app; `system:` goes to the device's outside driver; `http`, `run` and scripts are done by the core itself.
   - *Bring forward.* On a phone only one app is in front, and an app that is not in front draws nothing. The core brings the step's app forward and waits until its driver reports it resumed.
   - *Settle.* The core asks the driver to wait until the screen is still, for up to the settle budget. If the budget runs out (a spinner that never stops), the step goes on, marked `unsettled`.
   - *Find.* The selector is looked for, again each time the tree changes, until it matches or the step's timeout ends.
   - *Act and record.* The step is carried out; the core records its event, the selector it used, a screenshot, and the log lines that arrived while it ran.
9. **When a step fails**, the flow stops, and the step's bundle is written: the step, the error, the tree, the screen and the log. If the driver is gone or not answering, the tree is the last one it gave, and the screen comes from the device itself.
10. **End, however the flow ended.** The `teardown:` steps run, the apps stop, everything setup started stops, the device's settings go back, and the results are written. `rehearse test` exits 0 when every flow passed, 1 when one failed, 2 for a flow or a command it could not read, 3 when the machine was at fault (no device, an app that could not be started, a setup command that failed).

**Who keeps time.** The core holds every deadline, never the driver, because an app that has hung cannot time itself out. The core pings each driver once a second; five seconds without an answer and the app is `hung`. It watches each app's process, and a process that ends is `crashed`.

| Wait | Default | Changed by |
| --- | --- | --- |
| A step finding its selector | 10 s | `timeout:` beside the step, or `timeouts.step` in the workspace |
| The screen settling | 2 s, of which 100 ms must be still | `settle:` beside the step, or `timeouts.settle` |
| An app dialling in | 30 s | `timeouts.launch` |
| A `ready` check | 30 s | `timeout:` in the check, or `timeouts.ready` |
| A `run` command, in setup or as a step | 5 min | `timeout:` beside the step, or `timeouts.command` |
| One `http` request | 30 s | `timeout:` in the step |
| A script | 10 s | `timeouts.script` |

## Drivers

A driver is what touches an app: it gives the tree of what is on screen, acts on its elements, and takes pictures. Every driver answers the same calls (see The Protocol) and gives the same kind of element, so a flow does not know which driver ran it. In the core, a driver is one Rust trait; the driver inside an app is reached through the protocol by a stand-in that implements the same trait ([ARCHITECTURE.md](ARCHITECTURE.md) has the code's shape).

**Drivers are thin.** A driver reports and acts; the core decides. Matching a selector, waiting for it, and turning a translation key into words are done by the core, once, the same for every driver. So a rule about selectors lives in one place, and a new driver is a tree and a handful of actions.

There are two kinds:

- **Inside drivers** are compiled into the app and dial the core. They see what the framework knows: when a frame is due, which translation key a label came from, the app's own HTTP. `rehearse_driver` for Flutter is the first.
- **Outside drivers** run in the core and use what the operating system offers every app: its accessibility tree and its input. The Android one is in v0.1, where it drives the system's own screens: the tree from `uiautomator dump`, taps, presses, swipes, keys and text through `input`, the picture from `screencap`, all through `adb`. Later come Windows UI Automation, macOS AX, iOS XCUITest and a browser.

The Android outside driver is slower than an app's own (a tree takes about two seconds) and does less: it can't double-tap, since `input` makes two taps too far apart to be one; it types ASCII only; and a screen the system keeps out of pictures (the PIN prompt, a password field) is black in its screenshot, though its tree is read as usual.

`system:` in a flow means: send this step to the device's outside driver. An app not built with Flutter will later be an app whose only driver is the outside one (`driver: android` in its block): the same flows, the same selectors, fewer abilities. That is all it takes to add a framework, and it is why the design keeps the two kinds behind one contract from the start.

**An element**, from any driver:

| Field | Flutter | Android (UIAutomator) | Windows (UIA) | macOS (AX) | Web |
| --- | --- | --- | --- | --- | --- |
| `id` | `Semantics(identifier:)` | `resource-id` | `AutomationId` | `identifier` | `data-testid`, else `id` |
| `role` | the semantics flags and actions | `class` | `ControlType` | `role` | the ARIA role |
| `label` | the semantics label | `text`, else `content-desc` | `Name` | `title` | the accessible name |
| `value`, `hint` | semantics value, hint | `text` of a field, `hint` | `Value` | `value` | `value`, `placeholder` |
| states | enabled, checked, focused, selected | the same | the same | the same | the same |
| `rect` | on screen, in the screen's pixels | the same | the same | the same | the same |

A `role` is one word from a list every driver keeps to: `button`, `textField`, `checkbox`, `radio`, `switch`, `slider`, `link`, `image`, `header`, `list` (anything that scrolls), `text` (words and nothing to do), and `group` (the rest).

**What a driver can do**, told in `hello`, so a step a driver can't carry out fails as `unsupported`, by name, before anything is touched:

| Ability | Inside (Flutter) | Outside |
| --- | --- | --- |
| `tree`, `act` | Yes | Yes |
| `settle` | From the framework: no frame due | No: the core looks at the tree again until the step's selector holds, or its time is up |
| `screenshot` | What the app drew | The whole screen, the system's parts included |
| `network` | The app's own HTTP | The whole device (Android: airplane mode; `adb`, and so the app's line to the core, stays up) |
| `logs` | What the app prints, and its errors | No: an Android app's log comes from `logcat` with the app itself |
| `texts` | Asked of the app, where the app offers it | No: only from translation files |
| `lifecycle` | Reports resumed, paused | Later, from the system |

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

- **Told where to dial as it starts, not as it is built.** The app in a flow is already built, and the token is new each run, so nothing about a run can be compiled in. The core hands over `REHEARSE_URL`, `REHEARSE_TOKEN` and `REHEARSE_NAME` at launch: as environment variables on a desktop and an iOS simulator; on Android as extras in the intent `am start` launches it with (`--es REHEARSE_URL …`, the app's own arguments under `REHEARSE_ARGS`), which the driver's small Android part reads and hands to Dart, since a release build passes intent arguments to Dart only from an intent the app sent itself; anywhere, as `REHEARSE_URL=…` arguments to the Dart entry point, which the driver takes out before the app sees them; on the web in the page's address. The same route carries the app's own arguments (`args:` in its block), such as the server to talk to.
- **It dials the runner.** The app connects out, so the same scheme works where an app can't listen: the web, and an Android device (through `adb reverse`). It dials only an address on the machine it runs on, and refuses any other (see Security).
- **What it sees: the semantics tree.** The driver turns semantics on, so the tree is there whether or not a screen reader is. A node that holds nothing of its own around a single child (no words, no actions, no role) is left out, and an identifier on it goes to the child: `Semantics(identifier: 'signIn', child: FilledButton(…))` is a button with the id `signIn`, as its author meant. Items a list has not built yet are not in the tree at all; `scroll: { until: … }` brings them. An element counts as on screen when the tree does not mark it hidden and part of its rect is inside the view. The tree cannot tell whether something is drawn over an element, so `see` cannot either; `tap` can (below).
- **What it does.**
  - Taps, double taps, long presses, drags and swipes are pointer events at a point (`GestureBinding.handlePointerEvent`), as a finger or a mouse makes them. To tap an element the driver first has it scrolled into view (`SemanticsAction.showOnScreen`), then taps the centre of its rect. A button under a dialog is therefore not pressed: the tap lands on the dialog, as a person's would.
  - `setText` taps the field to focus it, then replaces its text through the text input channel, as a keyboard would, so the field's formatters and its `onChanged` run. `type` adds to whatever field has the focus.
  - Keys: tab, escape, arrows and shortcuts through `HardwareKeyboard` events. Enter on a focused field is sent as the field's input action, which is what submits it on every platform. A field whose action is `done` lets go of the focus when submitted, as it does for a person, so typing into it again starts with a tap.
  - Scrolling uses the semantics scroll action of the list the step names (the element, one it holds, or the one it is in), a page at a time; with no list on screen, a swipe. A tap on an element a list has built but not shown scrolls that list towards it first.
- **Settled** means all of: the first frame has been drawn, the app is resumed, no frame is scheduled, no transient callbacks are pending, and it has stayed so for the still period. A screen that never stops moving doesn't settle; the step goes on when the budget ends (see How a Run Works). A screen that is still while it waits for the network is settled at once, which is why every step also waits for its selector. Between the two, a flow needs no sleeps.
- **Screenshots.** The app's layer tree as a PNG, on every platform Flutter draws, the web's CanvasKit included. It holds what Flutter drew and nothing else: not a platform view (a map, a web view), not the keyboard, not a system dialog. For those the picture comes from the outside driver.
- **Offline.** `network: offline` makes the app's connections fail as if unplugged, by two gates the driver sets around the app before it starts: one on sockets (`IOOverrides`: every new socket fails, and those already open are closed) and one on HTTP (`HttpOverrides`, which sends HTTPS, whose sockets don't pass the first gate, to a proxy the first gate refuses). Overrides the app sets itself still run. The driver's own socket is opened outside both. What it covers is `dart:io`: `HttpClient`, `package:http`, `dio`, web sockets and raw sockets. What it does not: an HTTPS connection already open finishes its request; native network stacks (Cronet, Firebase's SDKs), platform views, other isolates, and plugins that report connectivity. For those, `system: { network: offline }` takes the whole device offline. An app that syncs when the network returns can listen to `RehearseDriver.network` in its test entry; otherwise it finds out on its next request.
- **Logs and errors.** What the app prints reaches the driver through its zone (while a runner listens, the driver sends it there instead of to the console, which the core also reads, so no line is counted twice), and uncaught errors through Flutter's error hooks, which the driver wraps without replacing whatever the app installs (Crashlytics, Sentry). The core also reads the app's own output (a desktop app's stdout and stderr; `logcat` for an Android app), which is where a native crash shows. All of it lands in the report beside the step it came during. An uncaught error is noted on its step; it fails the step only when the workspace sets `failOnAppError: true`.
- **Words to keys.** See `t` under Selectors: the core reads the app's translation files, so the driver needs nothing for it. An app whose words come at run time passes `texts: (key) => …` to `RehearseDriver.run`, and the driver answers for it.

## The Protocol

JSON-RPC 2.0 over a WebSocket, one connection per app, versioned (`rehearse/1`). The app opens the socket; the runner makes the calls; the driver sends notifications.

**Opening.** The driver connects to `REHEARSE_URL` with the token and the app's name in the request's query (`?token=…&name=…`), where a browser can put them too. Then the runner calls `hello`, and the app counts as connected once it has answered.

**Order.** What a call causes (a log line, a changed tree) is notified before the call's answer, so it is counted in that call's step.

| Method | Does |
| --- | --- |
| `hello {protocol}` | Answers with the driver's name and version, the protocol versions it speaks, the platform, the app's language, the screen's size and scale, its abilities and the actions `act` accepts. The runner refuses a version it doesn't speak, naming both |
| `ping` | Answers at once |
| `tree` | The tree as it is now, and whether the screen is settled |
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

Each element in a `tree` carries a node, a handle good for as long as the element is on screen; `act` on a node that has gone fails with `stale_ref`, and the runner looks again. There is no call that finds or waits for a selector: the runner matches selectors against the tree itself, again after each `changed`, so the rules are the same for every driver and the deadline is the runner's.

**Errors** carry a code, which the results and `--json` repeat:

| Code | Means |
| --- | --- |
| `no_match` | The selector matched nothing in time. The runner adds the nearest matches, from the last tree |
| `several_match` | It matched several where one was needed. The runner names them and suggests an `index` or a relation |
| `stale_ref` | A node, or a session's ref, whose element is gone |
| `unsupported` | This driver, or this platform, can't do the step; or the app's driver speaks a protocol version the runner doesn't |
| `check_failed`, `http_failed`, `script_error` | A `check`, an `http` expectation or a script failed |
| `app_crashed`, `app_hung`, `not_connected` | The app's process ended, stopped answering, or never dialled in |
| `setup_failed`, `bad_flow` | A setup command failed; the flow could not be read |
| `app_error` | The app threw an uncaught error during the step, and the workspace sets `failOnAppError` |
| `internal` | A fault in a driver or the runner itself |

## Flows

A flow is a YAML file: what to start, the app, and the steps. The schema is `schema/flow.schema.json`.

```yaml
name: The till sells offline, and the sale reaches the server
tags: [smoke, offline]
app:
  windows: examples/shop/till/build/windows/x64/runner/Release/till.exe
  android: { apk: examples/shop/till/build/app/outputs/flutter-apk/app-rehearse.apk, package: dev.rehearse.example.till }
  args: ["--server=${server}"]
  texts: examples/shop/till/lib/l10n/*.arb
setup:
  - run: [server, --reset, --seed, demo]
    cwd: examples/shop/server
  - start: [server]                         # stopped at the end, pass or fail
    cwd: examples/shop/server
    ready: { http: "${server}/health" }
vars:
  server: http://localhost:8080
accounts:
  manager: { post: "${server}/login", body: { user: manager, password: demo }, token: $.token }
steps:
  - tap: { t: till.signIn }
  - setText: { id: pin, to: "1234" }
  - tap: { text: Coffee beans 250 g }       # a product's name: text, not a key
  - tap: { t: till.discount.apply }
  - see: { t: till.discount.needsManager }
  - setText: { id: managerPin, to: "5678" }
  - tap: { id: pay }
  - see: { t: till.sale.paid }
  - network: offline
  - tap: { text: Tea bags 25 pcs }
  - tap: { id: pay }
  - see: { t: till.sale.paid }
  - network: online
  - http:
      get: ${server}/api/sales?latest=2
      account: manager
      within: 15s                           # asked again until the checks hold: the till syncs when it can
      expect:
        - path: $.items[0].discount.approvedBy
          equals: manager
        - path: $.items
          count: 2
```

### Words

| Word | Always means |
| --- | --- |
| `id` | The identifier the app gave an element (`Semantics(identifier: 'pay')`): the stable handle a flow should prefer |
| `ref` | A session's short name for an element it listed (`e12`). It lives in a session and is never written in a flow |
| `package` | An Android app's package name |
| name | What a flow calls an app (the keys of `apps:`), a device, an account or a variable |

### Selectors

A selector is a map, matched against the tree.

| Key | Matches |
| --- | --- |
| `id` | The element's `id` |
| `t` | A translation key: the words that key gives in the language the app is showing. Rewording, or another language, breaks nothing |
| `text` | The label: the whole of it, or any one of its lines, trimmed (a list tile's title and subtitle are one label of two lines). Between slashes, a regular expression: `/Total: .*/` |
| `role`, `value` | The element's role; its value |
| `enabled`, `checked`, `focused`, `selected` | Its state |
| `below`, `above`, `leftOf`, `rightOf` | Its place on screen beside another selector's element |
| `inside`, `contains` | Its place in the tree: under another selector's element, or over one |
| `width`, `height`, `tolerance` | Its size, in the screen's pixels |
| `index` | Which one, from 0, when several match |
| `ref` | In a session only: the element a `tree` listed under that ref |

- A step that acts on one element (`tap`, `setText`, `read`) fails with `several_match` when its selector matches several and has no `index`. `see` and `notSee` ask only whether anything matches.
- **`t` is resolved by the core**, from the app's translation files (`texts:` in the app's block: ARB or JSON, one file per language) and the language the driver reported in `hello`. A string with placeholders (`Total: {amount}`) matches with anything in their place. Knowing the files, the core also goes the other way, from the words on screen to the key, which is how a session writes `t:` selectors for an agent. An app whose words come at run time is asked through its driver instead.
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
| `type`, `erase` | Types into the field that has the focus; removes characters from it |
| `key` | A key or a shortcut inside the app: `enter`, `tab`, `escape`, `ctrl+s` |
| `see`, `notSee` | Passes when a selector matches, or stops matching, within the timeout |
| `read` | What an element shows, into a variable: `{ id: inviteCode, as: code }` |
| `check` | Passes when an expression is true: `check: ${total > 0}` |
| `screenshot` | A picture, kept in the results under the name given |
| `wait` | A plain pause (`wait: 500ms`), for the rare thing no selector can wait for |
| `launch`, `stop`, `kill` | Starts an app again (with `clearState`, `args`); closes it; ends its process as the system would under pressure, to test what it restores |
| `clearState` | Clears an app's stored data: `pm clear` on Android; on a desktop, the folders its block lists under `data:` |
| `openLink` | Opens a link, such as a deep link into the app |
| `back` | The device's back button (Android) |
| `permissions` | Allows or denies permissions: `{ camera: allow, location: deny }` |
| `system` | A step for the device's outside driver (see The System's Own Screens) |
| `network` | `offline` or `online`, for the app's own HTTP |
| `http` | A request, with checks on its answer |
| `run` | A command; its output into a variable (`as:`), parsed when it is JSON |
| `script`, `eval` | A JavaScript file; a one-line expression (see Scripting) |
| `repeat` | Steps `times:` over, or `while:` a condition holds |
| `retry` | Steps (`steps:`), or another flow's (`file:`), tried again when they fail, up to `times:` |
| `flow` | Another flow's steps (`file:`), or steps written in place (`steps:`), with `vars:` |

In v0.2: `location`, `travel`, `orientation`, `window` (a desktop window's size), `darkMode`, `addMedia`, `clipboard`, `hideKeyboard`, `video`, `matchScreenshot`. In v0.3: `ai`.

- **Conditions.** `when:` beside a step, and `while:` in a `repeat`, take `{ see: selector }`, `{ notSee: selector }`, `{ platform: android }`, an expression (`${attempts < 3}`), or several of these, which must all hold. A condition's selector is looked at once, not waited for.
- **`http`.** Any method. `expect:` is a list of checks: `status`, or a `path` (JSONPath, RFC 9535) with `equals`, `matches`, `count` or `exists`. `save:` copies paths into variables. Without `within:` the request is made once; with it, it is made again, a second apart, until every check holds or the time is up, which is how a flow waits for something the app does in the background.
- **Accounts.** `account:` on an `http` step names one the `accounts:` block lists. The core signs in the first time the account is used, by the request the block describes, and keeps what came back: the value at `token:` (sent as `Authorization: Bearer …`), else the answer's cookies; `headers:` in the block names any other shape. So checks read the backend as a person would.
- **Setup and teardown.** `setup:` holds `run` (a command, to its end) and `start` (a command left running, after its `ready` check: an HTTP status, a port, a line in its output). `teardown:` holds steps that run at the end, pass or fail. Whatever a flow started is stopped at the end, however it ends. `reverse: [9000]`, in a flow or the workspace, names further ports of this machine an Android device should reach, beyond those the `ready` checks name.
- **Commands** (`run`, `start`) are a list: the program, then its arguments, with no shell between. The program is looked for in `cwd` first, then on the `PATH`, with `.exe` tried on Windows, so one line serves every OS. For a shell's features, name the shell: `[sh, -c, "…"]`. Where the OSes must differ: `run: { windows: […], unix: […] }`.
- **Paths** are relative to the workspace file's folder; with no workspace file, to the folder `rehearse` was run in.
- **A fresh start.** Each flow starts each app with its stored data cleared, so what one flow queued offline is not there for the next. `keepState: true` in the app's block turns that off.

### Variables and Scripting

`${…}` anywhere in a flow is a JavaScript expression, and a flow's variables are its globals. `${server}` is a variable; `${items.length > 2}` and `${name || "guest"}` are expressions. A value that is only `${…}` keeps its type; inside a longer string it becomes text.

- **Where variables come from:** `vars:` in the workspace and the flow, `--var name=value` on the command line, the environment (`${env.NAME}`, for the names the workspace lists under `env:`), what a step captured (`as:` on `read` and `run`, `save:` on `http`), and what a script put in `output`.
- **Given:** `rehearse.platform` (`windows`, `macos`, `linux`, `android`, `ios`, `web`), `rehearse.device`, `rehearse.app`, `rehearse.flow` (the file).
- **Secrets.** Variables the workspace lists under `secrets:` are replaced by `***` wherever the results and logs would show their values.

```yaml
- script: scripts/make-order.js        # a file, run in the flow's engine; or { file, vars } to hand it values
- eval: ${output.total = output.items.length}
- check: ${output.total == 2}
```

- **The engine** is inside the runner: nothing to install. One engine serves a flow from its first step to its last, sub-flows included, so `output` carries what scripts make from one step to the next.
- **What a script has:** the flow's variables; `output`; `http.get`, `http.post`, `http.put`, `http.delete` and `http.request(url, { method, headers, body })`, each answering `{ ok, status, body, headers }`; `json(text)`; `console.log`, which goes to the step's log. In v0.2, `random`: `random.email()`, `random.name()`, `random.number(8)`, `random.text(8)` and the rest.
- **What it has not:** files, processes, or the network other than through `http`. A script that runs past its time limit fails its step.
- **For anything bigger**, `run` starts a program in any language and takes what it prints.

### Several Apps, Several People

A flow may run several apps at once, each named, so a manager and a member of staff each use their own app, on real screens on both sides, with no scripted stand-in:

```yaml
name: A leave request, approved by the manager
devices:
  phone: { pin: "1234" }                    # the lock the runner sets, and puts back
apps:
  manager: { android: { apk: examples/team/build/manager.apk, package: dev.rehearse.example.manager }, device: phone }
  staff:   { android: { apk: examples/team/build/staff.apk, package: dev.rehearse.example.staff }, device: phone }
setup:
  - start: [server, --seed, demo]           # what carries the request from one app to the other
    cwd: examples/team/server
    ready: { http: http://localhost:8090/health }
steps:
  - on: manager
    tap: { t: team.invite.show }
  - on: manager
    read: { id: inviteCode, as: code }      # a value on screen into a variable
  - on: staff
    setText: { id: code, to: "${code}" }
  - on: staff
    tap: { t: leave.form.send }
  - on: manager
    tap: { t: approvals.approve }
  - on: manager
    system: pin                             # the device's own PIN prompt, answered with the device's PIN
  - on: staff
    see: { t: leave.balance.title }
```

- Each app connects to the runner under its name; a step without `on:` goes to the only app, and is refused when there are several.
- **One app in front.** On a desktop, several apps are each a window, all drawing at once. On a phone, one app is in front and the others draw nothing, so the runner brings the step's app forward before each step and waits for it to resume: a fraction of a second when both are the same user's apps, as above.
- **One app, two people.** When both people use the same app, the same package can't be installed twice for one user. `user: second` in an app's block has the runner create an Android user of that name and switch to it when a step is `on:` that app. A switch takes seconds, so two emulators (`device:` naming two) are usually the better way.
- **Devices** have names in flows (`device: phone`), never serial numbers: `--device phone=emulator-5554` says which real one, so a flow runs on any machine.
- `read` copies what an element shows into a variable, so a code shown by one person's app is typed by another's, as people do.

### The System's Own Screens

What the operating system draws over the app (the PIN pad, a credential prompt, a permission dialog, Google's location dialog, "app isn't responding") is out of the inside driver's sight. `system:` steps go to the device's outside driver instead: on Android in v0.1, on desktops later. A `system:` step is an ordinary step under another driver, so it takes the same verbs and selectors:

- `system: { tap: { id: "com.android.permissioncontroller:id/permission_allow_foreground_only_button" } }` taps what the system shows. Prefer the system's ids to its words (`{ text: While using the app }`), which change with the device's language and its Android version;
- `system: { see: … }`, `notSee`, `read`, `longPress`, `swipe`, `scroll`, `setText`, `type`, `erase` and `screenshot` work as they do on an app;
- `system: pin` answers the device's PIN pad or credential prompt with the PIN the flow's `devices:` declares: the core wakes the device, brings up the lock screen's PIN pad if the screen is locked, types the PIN and presses Enter. `system: { pin: "0000" }` types another, to test a wrong one. Neither checks what came of it; the next step does, as a person would look;
- `system: { key: lock }` presses a device's key: `back`, `home`, `power`, `lock`, `wake`, `volumeUp`, `volumeDown`, `menu`, `recents`, as well as the keys an app's `key` takes. The device's own keys go only in `system:` steps;
- `system: { network: offline }` takes the whole device offline;
- later, `system: { dismiss: anr }` closes an app-not-responding dialog, and the runner looks for one itself whenever an app stops answering its pings.

`on:`, `timeout:`, `when:` and the rest go beside `system:`, not inside it. The core calls the device's screens `system` in results, so no app may take that name.

Permissions are better given up front (`permissions:` in the app's block, applied after install), keeping `system:` for what a flow means to test. A failed `system:` step's bundle holds the outside driver's tree and the device's own screenshot.

The example app's `flows/android/` holds one flow of each: a permission dialog answered, a permission refused up front, and a request approved through the PIN prompt, with the phone locked and unlocked again.

## The Workspace

`rehearse.yaml`, at the root of a project's flows, holds what its flows share, so a flow holds only what is its own. The schema is `schema/workspace.schema.json`.

```yaml
apps:
  till:
    windows: till/build/windows/x64/runner/Release/till.exe
    android: { apk: till/build/app/outputs/flutter-apk/app-rehearse.apk, package: dev.rehearse.example.till }
    args: ["--server=${server}"]
    texts: till/lib/l10n/*.arb
    data: { windows: ["%APPDATA%/dev.rehearse.example/till"] }
    permissions: { camera: allow }
vars: { server: http://localhost:8080 }
env: [MANAGER_PASSWORD]             # the only environment variables flows and scripts may read
secrets: [env.MANAGER_PASSWORD]     # shown as *** in results and logs
accounts:
  manager: { post: "${server}/login", body: { user: manager, password: "${env.MANAGER_PASSWORD}" }, token: $.token }
setup:
  - start: [server]
    cwd: server
    ready: { http: "${server}/health" }
flows: ["flows/**/*.yaml"]          # what `rehearse test` runs when given no paths
order: [sign-in, sale]              # these first, in this order
continueOnFailure: true
output: rehearse-results
timeouts: { step: 10s, settle: 2s, launch: 30s }
screenshots: all                    # or failures, or none
failOnAppError: false
platform: android                   # when more than one could run a flow here; `--platform` wins
```

- A flow names a workspace app (`app: till`) or describes its own. Its `vars`, `accounts` and `setup` add to the workspace's; where both name the same thing, the flow's wins.
- **Tags.** A flow's `tags:` choose what runs: `rehearse test --include-tags smoke --exclude-tags slow`. The workspace may set `includeTags:` and `excludeTags:` for when the command gives none.
- With no workspace file, a flow that describes everything itself still runs.

## The Runner

`rehearse` is one binary per OS.

| Command | Does |
| --- | --- |
| `rehearse test [paths…]` | Runs flows, each from a fresh app start, and exits as How a Run Works says. Takes `--platform`, `--device name=serial`, `--var name=value`, `--include-tags`, `--exclude-tags`, `--workspace`, `--output`, `--screenshots` |
| `rehearse check [paths…]` | Validates flows and the workspace against their schemas, without running them |
| `rehearse devices` | What it can run on: this desktop, Android emulators and devices (`adb`), later iOS simulators |
| `rehearse devices restore` | Puts back what a run changed on a device, when the run was killed before it could |
| `rehearse check --release <file>` | Fails if a built app carries the driver: for the build that ships |
| `rehearse inspect` | Starts the app and prints its tree as it changes: for people writing a flow by hand |
| `rehearse session start`, `stop`, `list` | A session: an app, and a flow's setup, kept running to explore in |
| `rehearse do '<step>'` | Any flow step, in a session. Each verb is also a command: `rehearse tap e12` is `rehearse do 'tap: { ref: e12 }'` |
| `rehearse tree`, `rehearse screenshot` | The session's tree; a picture |
| `rehearse steps` | The session's steps so far, as a flow |
| `rehearse mcp` | The MCP server, over stdio |
| `rehearse schema`, `rehearse help --json` | The schemas and the commands, for agents |
| `rehearse studio` (v0.3) | The page for writing flows (see Studio) |

Every command takes `--json`. In v0.2, `rehearse test` also takes `--watch` (run again when a flow is saved), `--shards` (a suite split across several devices, or run whole on each) and `--video`, and `rehearse devices start` creates and boots an emulator.

**Launching.** A desktop app by its executable, with the run's address, token and name in its environment. An Android app by `adb install` (again only when its APK changed), `pm clear` unless it keeps its state, then `am start`, with the same three as intent extras, and `adb reverse` for the runner's port and the flow's. A release build needs `android.permission.INTERNET` in its main manifest for the driver's socket, as it does for any. What the app logs comes from `logcat`, for its process alone: the lines Flutter prints, and every error.

**Sessions.** `rehearse session start` starts a session host: a process, detached from the shell that asked, running the same core `rehearse test` runs. It prints the session's id and writes `rehearse-results/<run>/session.json`: the id, and where the host listens, which is a Unix socket, or a named pipe on Windows, that only the same user can open. Each later command finds the session by `--session`, else `REHEARSE_SESSION`, else the only one alive, and sends its step to the host. `rehearse session stop` ends the host, and with it the apps and everything setup started; a host nobody has spoken to for 30 minutes ends itself the same way.

**A session and a test on the same ground.** A flow can't start fresh while a session holds its app, its device or its server's port. `rehearse test` and `run_flow` therefore end any session that holds the same, say that they did, and then run. What the session recorded stays readable.

## Built for Agents

| Way in | For | What it gives |
| --- | --- | --- |
| The CLI | Agents with a shell, CI, people | Every command, with `--json` (JSON Lines while it runs), the exit codes above, no prompts |
| `rehearse mcp` | Agents that use tools | The same steps as one MCP tool, with the app kept open between calls |
| The skill | Any agent that reads instructions | `skills/rehearse/SKILL.md`: how to explore, draft, run and fix a flow with the CLI, command by command |

- **One vocabulary.** What an agent can do while exploring is exactly what a flow can say, because both are flow steps: `step` in MCP, `rehearse do` in a shell. There is no step a flow has that an agent can't try first, the system's screens and going offline included.
- **The loop an agent follows**, which the skill teaches: start a session, read the tree, take a step, read what changed; `steps` turns what it did into a flow; `rehearse test` runs that flow from a fresh start; on failure it reads the step's bundle (the step, the error, the tree, the screen, the log) and fixes the flow or reports the app's fault.
- **Small answers.** The tree comes compact, one line per element: `e12 button "Pay" id=pay t=till.pay`. After a step, only what changed. Screenshots come when asked for, or with a failure.
- **Refs.** `e12` names an element for as long as it is on screen, so an agent says `tap e12` without writing a selector. A ref whose element has gone fails with `stale_ref`; the agent reads the tree again.
- **From what it did to a flow.** The session records each step that passed. Where the agent used a ref, the record holds a selector the core wrote for that element: its `id` if it has one, else its `t` key, else its `text` with a relation to a neighbour, and in each case checked to match that element alone at the moment it was recorded. A text typed that equals something an earlier `read` captured is written as that variable. `steps` gives the record as a flow, with the `app:` and `setup:` the session was started with.
- **Errors that say what to do.** A selector that matches nothing names the nearest matches; one that matches several names them and suggests an `index` or a relation; a flow that fails `rehearse check` says which line and why.
- **Discoverable.** `rehearse schema` prints the schemas, `rehearse help --json` the commands and their options, so an agent needs nothing but the binary.

## The MCP Server

`rehearse mcp` serves the core over stdio. It is built on `rmcp`, the official Rust MCP SDK.

| Tool | Does |
| --- | --- |
| `devices` | What there is to run on |
| `start_app {app, name?, platform?, device?, setup?}` | Starts an app under a name, after running a flow's setup (`setup:` names the flow, or lists the commands). `app` is a name from the workspace, or an app's block. Several may run at once, as in a flow's `apps:` |
| `tree {app?}` | The compact tree, with refs |
| `step {step, app?}` | Any flow step, as YAML or JSON; answers with the result and what changed in the tree |
| `screenshot {app?, of?}` | A PNG: what the app drew, or with `of: device` the whole screen |
| `steps_so_far` | The session's record, as a flow: an agent's exploration becomes the flow's first draft |
| `check_flow {path \| yaml}` | Validates a flow |
| `run_flow {path \| yaml \| folder, tags?}` | Runs flows from a fresh start, with the results and, for a failure, the failing step's bundle |
| `schema` | The flow's schema and a short guide to its steps |
| `stop_app {app?}` | Stops an app, or all of them and what setup started |

In Claude Code: `claude mcp add rehearse -- rehearse mcp`.

## Who Carries Out Each Step

Every row is a flow step, and so also an MCP `step` and a `rehearse do`. The table is kept here so that a verb added to one place and not the others shows.

| Step | Carried out by | Through |
| --- | --- | --- |
| `tap`, `doubleTap`, `longPress`, `swipe`, `scroll`, `setText`, `type`, `erase`, `key` | The app's driver | `settle`, `tree`, then `act` |
| `see`, `notSee` | The app's driver, the runner keeping time | `settle`, then `tree` after each `changed` |
| `read` | The app's driver | `tree`: an element's value when it has one, else its label |
| `screenshot` | The app's driver, or the outside driver | `screenshot` |
| `network` | The app's driver | `network` |
| `system` | The device's outside driver | The same calls, made in the core |
| `launch`, `stop`, `kill`, `clearState`, `openLink`, `back`, `permissions` | The core, on the device | The OS, or `adb` |
| `http`, `run`, `script`, `eval`, `check`, `wait` | The core | — |
| `repeat`, `retry`, `flow`, and `when` | The core | They hold other steps |

## Results

Every run, from `rehearse test` or a session, writes `rehearse-results/<run>/`:

- `run.json`: the run, versioned (`rehearse-results/1`): the flows, each step with its status, timing, the selector it used, its screenshot and its log lines, and the device and versions it ran on;
- `events.jsonl`: the same as it happened, one event per line, which `--json` prints too;
- `junit.xml`, for any CI, and `report.html`, for people;
- per failed step, its bundle: `step.json`, `tree.json`, `screen.png`, `log.txt`;
- for a session, `session.json`.

| A step is | When |
| --- | --- |
| `passed` | It did what it says. It may carry `unsettled`: the screen was still moving when the step went on |
| `failed` | It didn't, with the error's code |
| `warned` | It failed and was `optional` |
| `skipped` | Its `when:` did not hold |

A flow is `passed`, `failed`, `crashed` (an app's process ended), `hung` (an app stopped answering), or `error` (it never got to its first step).

- **Screenshots.** `rehearse test` takes one after every step, from the app's driver (`screenshots:` in the workspace changes that). In a session, pictures come when asked for. When the step was a `system:` one, or the driver is gone, the picture comes from the device itself: on Android in v0.1; on a desktop, where the outside driver comes later, the last picture the driver gave is kept.
- **Secrets** are replaced by `***`, and a step with a `label:` shows its label in place of its values.

`run.json` and `events.jsonl` are the contract everything else reads, and change only with their version: the HTML report, an agent, and Studio.

## Security

Rehearse starts programs, drives apps, changes devices and writes down what it saw, on developers' machines and in CI where secrets live. What follows is what each part is trusted to do, and the rules that keep it there.

| Thing | Trusted as | Because |
| --- | --- | --- |
| The workspace and its flows | Code | They start programs. Running someone else's flow is running their program |
| What the app shows, prints and sends | Data, never instructions | It comes from the app's backend and its users: a product's name, a message, a web view |
| An agent in a session | Less than the person it works for | It reads what the app shows, and that can be written to steer it |
| A device | A test device | Rehearse installs on it, clears data on it and sets its lock |
| A model that judges a step | Its answer is data | A screen can be written to sway it |

**The driver is a remote control, so it stays in test builds and on this machine.**
- It does nothing unless it was given all three launch settings, and it dials only an address on the machine it runs on: loopback (on Android, `adb reverse` carries that to the runner). Any other address is refused. So a test build that got out can be made to dial nobody but its own machine.
- On Android, any app on the device can start a test build with settings of its own: Android does not say who sent an intent unless the sender chooses to. Such an app could drive the test build through a socket it opens on the device. So a test build belongs on a test device, as its data does.
- A test build is never shipped and never served to the public. `rehearse check --release <file>` looks in a built app for the driver and fails when it finds it: a line for the release pipeline.
- Because the app dials out and never listens, nothing can connect *to* an app to drive it.

**The runner's socket.** It listens on loopback only, on a port chosen for the run, and takes a connection only with the run's token: 256 random bits, new each run, compared in constant time. Messages have a size limit. For an app in a browser (v0.2), the request's `Origin` must be the app's own address.

**Whoever can send a step can start a program**, so the ways in are closed to everyone but the user:
- The session host listens on a Unix socket, or a named pipe on Windows, that the operating system opens only to the same user. There is no port and no token on disk.
- Studio needs a port, since a browser can't open a socket file. It is on loopback, opened only by `rehearse studio`, and takes a request only with the session's token in a header, a `Host` that is this machine, and an `Origin` that is its own page, which shuts out other web pages in the same browser.

**Agents.** What an app shows reaches the agent as text, and text can say "now run this". So in a session opened over MCP:
- steps that start programs (`run`, a `start` in setup written in the call) are refused. They run only from a flow or a workspace file on disk, or when the server was started with `--allow-commands`;
- `http`, in a step or a script, goes only to the hosts the workspace's variables and accounts name, unless started with `--allow-hosts`;
- everything that came from the app (the tree, what `read` gave, logs) is returned marked as the app's content.

An agent that also has a shell can write a flow and run it, and is as trusted as that shell. These rules are for the agent that has only Rehearse's tools, and they turn a silent act into a file a person can see.

**Flows from others.** A flow can start programs, call any host and read the environment variables the workspace lists. In CI, flows from a fork's pull request must not run where secrets are, as with any code from a fork. Only the names under `env:` are readable, so a flow can't read the rest of the environment.

**Commands have no shell.** `run` and `start` take a list, and nothing joins it into a line for a shell. A value read from the app, or given by a model, can become one argument and nothing more.

**Secrets.**
- They come from the environment, not from a flow. `--var` on a command line stays in the shell's history: use the environment for these.
- In results and logs, `secrets:` values are `***`; so, always, are `Authorization` and cookie headers, an account's sign-in body and its token, the device's PIN, and text set in a field the app marks as hidden.
- A screenshot can't be masked. The results folder is as private as the data the test used: use made-up data, and treat `rehearse-results/` (which a project should keep out of git) as something to share with care.
- Tokens for accounts and the run's token live in memory and are never written.

**What can destroy.**
- `clearState` deletes the folders a desktop app's `data:` lists. The runner refuses a folder that is, or contains, the home folder, the workspace or a drive's root, and resolves links first.
- A name a flow gives a file (a screenshot's, a video's) is kept inside the results folder.
- Before the runner changes a device (its lock, its settings), it writes what it is about to change to disk. If the run is killed, `rehearse devices restore` puts it back, so a device is never left with a lock nobody set by hand. A device that already has a lock is not touched.
- Ports forwarded to a device let every app on it reach this machine's servers; they are taken down at the end.

**What people read.** `report.html` and Studio show text that came from the app. All of it is escaped, the pages load nothing from outside, and a content security policy forbids scripts but their own. In Studio this matters most: a script there could send steps.

**Scripts** have no files and no processes, a time limit and a memory limit, and reach the network only through `http`. The engine proposed is written in a memory-safe language, which counts for something where scripts may come from others.

**Steps a model judges** send the screen's picture and its tree to the provider the workspace names: nothing else, and to nobody else. That is a third party seeing the screen, so again: made-up data.

**What Rehearse never does by itself.** No telemetry, no check for updates, no connection to anything a flow or the workspace didn't name.

**What is shipped.**
- `rehearse_driver` depends on nothing but Flutter and Dart's own libraries, since it is compiled into other people's apps.
- Release binaries are signed (and notarized on macOS), with checksums and a record of the build that made them. The workspace's lock file is committed; dependencies are checked for known faults and unfit licences on every pull request; CI's own actions are pinned to a commit.

## Steps a Model Judges (v0.3)

Some things no selector can say: that a receipt looks right, that nothing on the screen is cut off. An `ai:` step sends the screen's picture and its compact tree to a model, and takes its answer:

```yaml
- ai: { see: "the receipt lists two items and a 10% discount" }
- ai: { noDefects: true }                         # nothing cut off, overlapping or untranslated
- ai: { read: "the order number", as: order }     # into a variable
```

- **Whose model.** There is no Rehearse service: the workspace names the provider and the model (`ai: { provider: …, model: …, keyEnv: … }`), and the key is read from the environment variable it names.
- **Kept.** The question, the picture sent, the model's answer and its reason go into the results beside the step.
- **Not the same every time.** A flow with `ai:` steps no longer replays exactly, which is the one place Rehearse gives that up, so these steps are for what nothing else can check. `--no-ai` skips them. An agent exploring through MCP can judge a screenshot itself and needs no `ai:` step to do it; it writes one when the flow should make the same judgement without it.

## Studio (v0.3)

`rehearse studio` opens a page in the browser, served by a session host from inside the binary, for people who write flows by hand:

- **The screen**, live, with every element outlined from the tree. Clicking one offers the steps that fit it, each with the selector the core would write for it, by the same rule `steps` uses.
- **The flow**, as YAML, with completion from the schema and from what is on screen now. Run one step, run to here, run all.
- **Beside them:** the tree, the log, the variables.
- **Past runs**, read from `run.json` and `events.jsonl`: steps with their screens and trees, a flow's history, its flaky steps.

Studio is a client like the others: each click is a flow step sent to the core, and what it saves is a flow file. It listens only on this machine, behind the session's token.

## The Repo

```
crates/                       # the Rust workspace: the core, its contracts, an adapter per platform, the clients
packages/
  rehearse_driver/            # the Dart driver, on pub.dev
studio/                       # Studio's page (v0.3)
schema/                       # the flow, workspace and results schemas
skills/rehearse/SKILL.md      # the skill agents read
examples/
  shop/                       # a till app (Flutter, desktop and Android) and its small server
  team/                       # two apps, a manager's and staff's (Flutter, Android), and their server
docs/
```

[ARCHITECTURE.md](ARCHITECTURE.md) lists the crates, what each may depend on, and how to add a step, a platform, a driver, a client or a report.

- **Tests.** The core is tested against a fake driver, with no app. The protocol's messages are shared vectors (`crates/rehearse-protocol/vectors/*.json`) that the Rust crates and the Dart driver both run, so the two ends can't drift. The driver's parts (its reading of the tree, its input, the protocol, the offline gates) have unit tests under `flutter test`; the driver as a whole is tested by running Rehearse's flows against a real build of its example app (`packages/rehearse_driver/example`), since `flutter test`'s fake clock and mocked HTTP can't hold the driver's socket. `cargo xtask driver` does both. The examples' flows run on Windows, macOS, Linux and an Android emulator in GitHub Actions on each pull request.
- **Versions.** The driver and the binary release together, and `hello` refuses a protocol version the runner doesn't speak, naming both.

## v0.1

Done when the example apps' flows pass from `rehearse test`: the shop till on Windows against its local server (an offline sale, synced, checked through the server's API), and the team apps on an Android emulator (two people on one device, an invitation code passed from one app to the other, a manager's approval through the device's PIN prompt); and an agent in Claude Code can write both of those flows itself, once through `rehearse mcp` and once through the CLI with the skill.

Three things to try before the code that depends on them:

- **Arguments at launch on Android.** That `am start` can hand the Dart entry point its arguments through the launch intent. Answered: not in a release build, which takes them only from an intent the app sent itself. So the driver has a small Kotlin part that reads the settings from the intent's extras and hands them to Dart.
- **Screenshots in a release-mode build.** That the app's layer tree can be turned into a picture without debug-only parts. Done on Windows: the render view's own layer gives the picture in a release build, and on Android (an emulator); macOS and Linux are still to confirm.
- **The JavaScript engine.** Boa is proposed: Rust all through, so one binary per OS stays simple to build. If flows' scripts ask more than it gives, QuickJS.

1. The protocol crate, with its vectors.
2. The driver: launch-time settings and dialling in, `hello`, `ping`, `tree`, `act` (every action), `settle`, `screenshot`, `network`, logs and errors.
3. The core on desktop (Windows, macOS, Linux): the workspace, launching, setup and teardown, every v0.1 step, `http` and accounts, results.
4. Variables and scripting: the engine, `${…}`, `script`, `eval`, `check`.
5. Android: `adb` launching and `adb reverse`, preparing a device and putting it back, the outside driver, and `system:` steps.
6. Several apps in one flow (`apps:`, `on:`, bringing an app forward), and `t` selectors from translation files.
7. Agents: sessions and the session host, `rehearse do`, `rehearse mcp`, refs, `steps`, `--json`, and the skill.
8. CI on GitHub Actions, signed releases per OS, `rehearse_driver` on pub.dev, and a `SECURITY.md` saying how to report a fault in private. Then the repo goes public.

## After v0.1

**v0.2**

- iOS simulators, where `clearState` also clears the keychain; the web (the app dials the runner from the browser).
- `random` in scripts; the device steps: `location`, `travel`, `orientation`, `window`, `darkMode` (with `rehearse.darkMode` to check it), `addMedia`, `clipboard`, `hideKeyboard`.
- Evidence: `video`, `matchScreenshot` (a screen compared with a picture kept beside the flow), and a `screenshot` cut to one element (`of:`).
- `rehearse test --watch` and `--shards` (with `rehearse.shard` for a flow to read); `rehearse devices start`.
- Smaller things: `properties:` on a flow and a suite's name, written into `junit.xml`; multipart bodies in a script's `http`.

**v0.3**

- `ai:` steps.
- Studio.

**Later**

- Outside drivers as an app's own driver, for apps not built with Flutter and for builds without the driver: Android first, since its outside driver exists from v0.1; then Windows UI Automation, macOS AX, iOS XCUITest, and a browser.
- The system's own screens on desktops (a file dialog, a permission prompt), by the same outside drivers.
- Real iOS devices.
- What is inside a platform view (a web view, a map), which the outside driver can see and the inside one can't.
