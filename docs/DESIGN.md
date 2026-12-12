# Rehearse: design

Rehearse runs an app through flows, steps written in YAML, and checks what it shows and what its backend recorded. Its first driver sits inside a Flutter app's test build, so one flow runs the same on Windows, macOS, Linux, Android, iOS and the web. Claude Code and other agents use it through an MCP server: an agent explores the running app, writes the flow, and the flow then replays with no agent in the loop, in CI or on a laptop.

Status: design, before v0.1. Licence: AGPL-3.0 for the runner, CLI and MCP server; MPL-2.0 for the Dart driver (see the README).

## Why

- **Desktop.** Flutter apps run on Windows, macOS and Linux as well as phones, and the tools that drive apps from outside mostly stop at phones. Flutter's own `integration_test` reaches desktops, but its tests are Dart compiled into the app, rebuilt on each change, and no agent can poke at the app between steps.
- **Agents.** An agent writing a UI test today guesses at the screen. Rehearse gives it the app's element tree and a screenshot at every step, and the same calls the flow will make, so what it writes is what it saw work.
- **The whole job.** A sale at a till is only done when the server holds it. Flows start the backend, seed it, drive the app, and check the backend's API in the same file.
- **Several people, real screens.** Many journeys take two people: one asks, another approves on their own device, sometimes through the device's own PIN prompt. Tests that script one side away miss the part most likely to break, and tools that find buttons by their words break when the words change. Rehearse runs several apps in one flow, finds what the app shows by stable ids or translation keys, and drives the system's own screens too.

## Not in v0.1

- Apps not built with Flutter (later, as OS accessibility drivers behind the same protocol: see Later).
- iOS devices and the web (v0.2; the protocol already allows them).
- The system's own screens on desktops (Windows UI Automation, macOS AX: later). Android's are in v0.1.
- Recording video, running devices in parallel, a hosted service.

## The Parts

```
 flows/*.yaml ──► rehearse (Rust CLI) ──► launches the app ──► rehearse_driver (Dart, in the app)
                     │  ▲                                          │
                     │  └────── JSON-RPC over WebSocket ───────────┘
                     ├── setup / teardown commands, HTTP checks against the backend
                     ├── reports: JUnit, HTML, a failure bundle per failed step
                     └── rehearse mcp: the same calls as MCP tools, over stdio
```

| Part | Language | Published as |
| --- | --- | --- |
| Driver | Dart | `rehearse_driver` on pub.dev, under MPL-2.0 |
| Runner and CLI | Rust | crate `rehearse-cli` (command `rehearse`), and a binary per OS on GitHub Releases, under AGPL-3.0 |
| MCP server | Rust | `rehearse mcp`, a subcommand of the same binary |
| Flow schema | JSON Schema | `schema/flow.schema.json`, for editors and agents |

## The Driver

A Dart package the app's test build starts. Release builds never carry it: the app imports it only from a separate entry point, so the release entry tree-shakes it away.

```dart
// lib/main_rehearse.dart: the test build's entry
import 'package:rehearse_driver/rehearse_driver.dart';
import 'main.dart' as app;

void main() {
  // Reads REHEARSE_URL, REHEARSE_TOKEN and REHEARSE_NAME from --dart-define.
  // `texts` resolves a translation key to the words on screen in the app's
  // current language, so flows can find a button by its key.
  RehearseDriver.start(texts: (key) => t[key]);
  app.main();
}
```

- **It dials the runner.** The runner listens on a local WebSocket and passes its address and a one-run token to the build (`--dart-define=REHEARSE_URL=…`, `REHEARSE_TOKEN=…`). The app connects out, so the same scheme works where an app can't listen: the web, and an Android emulator (`adb reverse`, or `10.0.2.2`).
- **What it sees: the semantics tree.** Each element: an id, its role (button, text field, checkbox…), label, value, hint, state flags (enabled, checked, focused, selected), its rect on screen, and its `identifier` when the app set one (`Semantics(identifier: 'pay')`, the stable handle a flow should prefer). Semantics are turned on by the driver, so the tree is there whether or not a screen reader is.
- **What it does.**
  - Taps, long presses, scrolls, and setting a field's text through semantics actions (`SemanticsAction.tap`, `setText`, `scrollUp`…), as a screen reader would; a field without `setText` gets its text through the text input channel, as a keyboard would.
  - Drags, swipes, and taps at a point through synthesized pointer events (`GestureBinding.handlePointerEvent`).
  - Keys: enter, tab, escape, and shortcuts, through `HardwareKeyboard` events.
- **Settled.** Before each step and each check, the driver waits until no frame is scheduled and no transient callbacks are pending, for a quiet period (100 ms by default), within the step's timeout. This is why a flow needs no sleeps.
- **Screenshots.** The root render boundary as a PNG (`toImage`), on every platform Flutter draws, the web's CanvasKit included.
- **Offline.** `network: offline` makes the app's HTTP fail as if unplugged (`HttpOverrides` on `dart:io` platforms), so a flow can test selling offline and syncing after.
- **Logs.** What the app prints and its uncaught errors stream to the runner, and land in the report beside the step they came during.

## The Protocol

JSON-RPC 2.0 over a WebSocket, one connection per app, versioned (`rehearse/1`). The runner is the client of each call; the driver pushes logs and errors as notifications.

| Method | Does |
| --- | --- |
| `hello` | The driver's version, the platform, the screen's size and scale; the runner checks the token and the protocol version |
| `tree` | The settled semantics tree |
| `find {selector}` | The elements a selector matches, with their rects |
| `act {selector, action, args}` | `tap`, `longPress`, `setText`, `scroll`, `drag`, `key` |
| `wait {selector?, gone?, timeoutMs}` | Until the screen settles, and a selector matches (or stops matching) |
| `screenshot` | A PNG |
| `network {online}` | Offline on, or off |

A selector is a map, matched against the settled tree: `id`, `t` (a translation key, matched as the words the app's `texts` resolves it to now: rewording or another language breaks nothing), `text` (the label, exactly or by regular expression), `role`, `value`, `enabled`, `checked`, and relations: `below`, `above`, `leftOf`, `rightOf`, `inside` (another selector), and `index` when several match. A selector that matches several elements without an `index` fails, naming them.

## Flows

A flow is a YAML file: what to start, the app, and the steps. The schema is `schema/flow.schema.json`.

```yaml
name: The till sells offline, and the sale reaches the server
app:
  windows: examples/shop/till/build/windows/x64/runner/Release/till.exe
  android: { apk: examples/shop/till/build/app/outputs/flutter-apk/app-rehearse.apk, id: dev.rehearse.example.till }
setup:
  - run: ./server --reset --seed demo
    cwd: examples/shop/server
  - start: ./server                       # stopped at the end, pass or fail
    cwd: examples/shop/server
    ready: { http: http://localhost:8080/health }
vars:
  server: http://localhost:8080
accounts:
  manager: { post: "${server}/login", body: { user: manager, password: demo } }
steps:
  - tap: { t: till.signIn }
  - setText: { id: pin, value: "1234" }
  - tap: { text: Coffee beans 250 g }     # a product's name: text, not a key
  - tap: { t: till.discount.apply }
  - see: { t: till.discount.needsManager }
  - setText: { id: managerPin, value: "5678" }
  - tap: { id: pay }
  - see: { t: till.sale.paid }
  - network: offline
  - tap: { text: Tea bags 25 pcs }
  - tap: { id: pay }
  - see: { t: till.sale.paid }
  - network: online
  - http:
      get: ${server}/api/sales?latest=2
      as: manager
      expect:
        - path: $.items[0].discount.approvedBy
          equals: manager
        - path: $.items.length()
          equals: 2
```

- **Steps:** `tap`, `longPress`, `setText`, `read` (what an element shows, into a variable), `system` (the system's own screens), `scroll` (until a selector shows), `swipe`, `key`, `see` and `notSee` (with a timeout), `screenshot`, `network`, `wait`, `http` (any method, with checks on its JSON by JSONPath), `run` (a command; its output into a variable), `repeat`, `when` (a step only when a selector matches), and `flow` (another flow's steps, with arguments).
- **Setup and teardown:** `run` waits for a command to end; `start` leaves one running until the flow ends, after its `ready` check (an HTTP status, a port, a line in its output). Whatever a flow started stops when it ends, however it ends.
- **Variables:** `vars`, the environment (`${env.NAME}`), and what a step captures (`as:` on `run`, `save:` on `http`).
- **Accounts:** `http` signs in as a named account the flow's `accounts:` block lists, by a login request it describes, so checks read the backend as a person would.
- **Selectors to prefer:** `id` where the app set one, else `t`. `text` is for what the app doesn't translate (a product's name, a person's), never for its own wording.

### Several apps, several people

A flow may run several apps at once, each named, each on its own device or user, so a manager and a member of staff each use their own app, on real screens on both sides, with no scripted stand-in:

```yaml
name: A leave request, approved by the manager
apps:
  manager: { android: { apk: examples/team/build/manager.apk, id: dev.rehearse.example.manager }, device: emulator-5554 }
  staff:   { android: { apk: examples/team/build/staff.apk, id: dev.rehearse.example.staff }, device: emulator-5554, user: 10 }
steps:
  - on: manager
    tap: { t: team.invite.show }
  - on: manager
    read: { id: inviteCode, as: code }     # a value on screen into a variable
  - on: staff
    setText: { id: code, value: "${code}" }
  - on: staff
    tap: { t: leave.form.send }
  - on: manager
    tap: { t: approvals.approve }
  - on: manager
    system: { pin: "1234" }                 # the device's own PIN prompt
  - on: staff
    see: { t: leave.balance.title }
```

- Each app connects to the runner under its name (`REHEARSE_NAME`); a step without `on:` goes to the only app, and is refused when there are several.
- Two apps may share a device: as two Android users (`user:`), or side by side on a desktop.
- `read` copies what an element shows into a variable, so a code shown by one person's app is typed by another's, as people do.

### The System's Own Screens

What the operating system draws over the app (the PIN pad, a credential prompt, a permission dialog, Google's location dialog, "app isn't responding") is out of the in-app driver's sight. `system:` steps drive it from outside, on Android in v0.1 through `adb` (UIAutomator's tree, `input tap` and `input text`):

- `system: { pin: "…" }` answers the device's PIN pad or credential prompt;
- `system: { tap: { text: Allow } }` or `{ id: android:id/button1 }` taps what the system shows;
- `system: { dismiss: anr }` closes an app-not-responding dialog, and is also done unasked between steps;
- setup may grant permissions up front (`grant: [android.permission.ACCESS_FINE_LOCATION]`), as most flows should, keeping `system:` for what a flow means to test.

A device's screen lock and its settings (animations off, the keyboard's suggestions off) are set by the runner before the first step, not by workarounds in each flow.

## The Runner

`rehearse` is one binary per OS.

| Command | Does |
| --- | --- |
| `rehearse test [paths…]` | Runs flows, each from a fresh app start; exits non-zero when any fails |
| `rehearse devices` | What it can run on: this desktop, Android emulators and devices (`adb`), later iOS simulators |
| `rehearse inspect` | Starts the app and prints its tree as it changes: for people writing a flow by hand |
| `rehearse mcp` | The MCP server, over stdio |
| `rehearse check [paths…]` | Validates flows against the schema, without running them |
| `rehearse session …`, `tree`, `tap`, `see`, `http`, `steps` | A session an agent explores in, as below |
| `rehearse schema`, `rehearse help --json` | The flow schema and the commands, for agents |

Every command takes `--json`.

Launching: a desktop app by its executable; Android by `adb install` and `am start` with the run's address and token passed through `adb reverse`. What a run did goes to `rehearse-results/<run>/` (see Results), with `report.html`, the steps and their screenshots, for people.

## Built for Agents

One core, three ways in, each complete on its own:

| Way in | For | What it gives |
| --- | --- | --- |
| The CLI | Agents with a shell, CI, people | Every command, with `--json` (JSON Lines while it runs), stable exit codes, no prompts |
| `rehearse mcp` | Agents that use tools | The same calls as MCP tools, with the app kept open between calls |
| The skill | Any agent that reads instructions | `skills/rehearse/SKILL.md`: how to explore, draft, run and fix a flow, with the commands for each step |

- **Sessions in the CLI too.** `rehearse session start` starts an app (and a flow's setup) and prints a session id; `rehearse tree`, `rehearse tap`, `rehearse see`, `rehearse http` and `rehearse steps` act on it; `rehearse session stop` ends it. An agent without MCP explores exactly as one with it.
- **The loop an agent follows**, which the skill teaches: start a session, read the tree, act, read what changed; `steps` turns what it did into a flow; `rehearse test` runs that flow from a fresh start; on failure it reads the step's bundle (the step, the error, the tree, the screen, the log) and fixes the flow or reports the app's fault.
- **Small answers.** The tree comes compact (one line per element: a short ref such as `e12`, role, label, value, id), and after an action only what changed. A ref holds for the session, so an agent says `tap e12` without writing a selector; `steps` writes the selector the ref was found by. Screenshots come when asked for, or with a failure.
- **Errors that say what to do.** A selector that matches nothing names the nearest matches; one that matches several names them and suggests an `index` or a relation; a flow that fails `rehearse check` says which line and why.
- **Discoverable.** `rehearse schema` prints the flow schema, `rehearse help --json` the commands and their options, so an agent needs nothing but the binary.

## Results

Every run, from `rehearse test` or a session, writes `rehearse-results/<run>/`:

- `run.json`: the run, versioned (`rehearse-results/1`): the flows, each step with its status, timing, the selector it used, its screenshot and its log lines, and the device and versions it ran on;
- `events.jsonl`: the same as it happened, one event per line, which `--json` prints too;
- `junit.xml`, for any CI;
- per failed step, its bundle: `step.json`, `tree.json`, `screen.png`, `log.txt`.

`run.json` and `events.jsonl` are the contract everything else reads, and change only with their version: the HTML report, an agent, and later a GUI.

## The MCP Server

`rehearse mcp` serves, over stdio, the calls a flow makes, so an agent explores with the same moves the flow will replay. It is built on `rmcp`, the official Rust MCP SDK.

| Tool | Does |
| --- | --- |
| `start_app {name?, platform, app?, setup?}` | Runs a flow's setup and starts an app under a name; several may run at once, as in a flow's `apps:` |
| `tree` | The settled tree, compact: one line per element with its id, role, label and value |
| `act {action, selector, args}` | As the protocol's `act`, then the new tree's changes |
| `see {selector, timeoutMs}` | Whether a selector matches, waiting up to its timeout |
| `screenshot` | A PNG |
| `http {…}` | An `http` step, with its answer |
| `run_flow {path}` | Runs a flow, with its result and, when it fails, the failing step's bundle |
| `steps_so_far` | The steps this session's `act`, `see` and `http` calls made, as flow YAML: an agent's exploration becomes the flow's first draft |
| `stop_app` | Stops the app and what its setup started |

Every tool but `start_app` takes `app`, the name of the app it acts on, when several run.

In Claude Code: `claude mcp add rehearse -- rehearse mcp`.

## The Repo

```
Cargo.toml                    # the Rust workspace
crates/
  rehearse-protocol/          # the protocol's messages and selectors (serde)
  rehearse-flow/              # parsing and checking flows, variables
  rehearse-runner/            # devices, launching, setup and teardown, steps, reports
  rehearse-mcp/               # the MCP server
  rehearse-cli/               # the `rehearse` binary
packages/
  rehearse_driver/            # the Dart driver, on pub.dev
schema/flow.schema.json
schema/results.schema.json
skills/rehearse/SKILL.md      # the skill agents read
examples/
  shop/                       # a till app (Flutter, desktop and Android) and its small server
  team/                       # two apps, a manager's and staff's (Flutter, Android)
docs/
```

- **Tests.** The protocol's messages are shared vectors (`crates/rehearse-protocol/vectors/*.json`) that the Rust crates and the Dart driver both run, so the two ends can't drift. The example app's flows run on Windows, macOS, Linux and an Android emulator in GitHub Actions on each pull request.
- **Versions.** The driver and the binary release together, and `hello` refuses a protocol version the runner doesn't speak, naming both.

## v0.1

Done when the example apps' flows pass from `rehearse test`: the shop till on Windows against its local server (an offline sale, synced, checked through the server's API), and the team apps on an Android emulator (two people on one device, an invitation code passed from one app to the other, a manager's approval through the device's PIN prompt); and an agent in Claude Code can write a working flow for an example app, through `rehearse mcp` and through the CLI with the skill.

1. The protocol crate, with its vectors.
2. The driver: hello, tree, find, act (tap, setText, scroll, key), wait, screenshot, network, logs; tested against the example apps with `flutter test`.
3. The runner on desktop (Windows, macOS, Linux): launching, setup and teardown, the steps above, `http`, reports.
4. Android: `adb` launching and `adb reverse`, two users on one device, the device's settings, and `system:` steps through UIAutomator.
5. Several apps in one flow (`apps:`, `on:`, `read`), and `t` selectors through the app's `texts`.
6. Agents: `rehearse mcp` with `steps_so_far`, the CLI's sessions and `--json`, `run.json` and `events.jsonl`, and the skill.
7. CI on GitHub Actions, releases per OS, `rehearse_driver` on pub.dev. Then the repo goes public.

## Later

- iOS simulators and devices; the web (the app dials the runner from the browser).
- Video of a run, devices in parallel, sharding a suite.
- Drivers for apps not built with Flutter, behind the same protocol: Windows UI Automation, macOS AX, Android UIAutomator, iOS XCUITest.
- Recording a flow from a person's taps (`rehearse record`).
- A GUI, reading only `run.json` and `events.jsonl`: first `rehearse ui`, a local web page over the results folder (runs, steps with their screens and trees, a flow's history and its flaky steps); then a website where a team's CI runs collect, for tracking them over time.
