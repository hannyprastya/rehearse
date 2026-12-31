# Rehearse: architecture

[DESIGN.md](DESIGN.md) says what Rehearse does. This says how its code is shaped, so that what is added goes in one place and breaks nothing else. What is planned is tracked in [the issues](https://github.com/hannyprastya/rehearse/issues); a planned feature's issue says where it goes in this shape.

## What Grows, and Where

Rehearse grows along a few lines. The architecture is chosen for these, and each has one home:

| To add | Where it goes | What stays untouched |
| --- | --- | --- |
| A step | One entry in the list of steps, and one file that carries it out | Every driver, every client |
| A platform | One crate that implements the device contract | The core, every step |
| A driver (another framework inside the app; an operating system's own tree outside it) | An inside driver: a package that speaks the protocol. An outside driver: in its platform's crate | The core, every step, every flow |
| A client | One crate that calls the core's API | The core |
| A kind of result | One subscriber to the core's events | The core, the other results |
| A selector key | The selector's type, and its rule in the core's matcher | Every driver |

If adding one of these means editing a second place by hand, the architecture has a fault, and the fault is fixed before the thing is added.

## The Shape: a Core, with Ports and Adapters

The core knows how to run a flow, and knows nothing about Flutter, `adb`, WebSockets or JUnit. Where it needs the outside world it names a contract (a port: a Rust trait), and each piece of the outside world is an adapter that fulfils it. This is the pattern usually called ports and adapters, or hexagonal architecture, and it fits because Rehearse grows by more adapters around one unchanging idea: take a step, on an app, and say what happened.

```
                     clients (they call the core)
            rehearse-cli      rehearse-mcp      rehearse-host
                                │
                                ▼
                    ┌───────────────────────┐
                    │     rehearse-core     │   runs flows: lifecycle, steps,
                    │                       │   selectors, variables, events
                    └───────────┬───────────┘
                                ▼ contracts
                    ┌───────────────────────┐
                    │    rehearse-ports     │   Driver · Hub · Device · Sink
                    └───────────┬───────────┘
                                ▲ fulfilled by
   ┌──────────────┬─────────────┼───────────────┬──────────────┐
 rehearse-     rehearse-     rehearse-       rehearse-
 remote        platform-     platform-       results
 (drivers in   desktop       android, -ios   (run.json,
 the app)                    (adb,           junit, html)
                             UIAutomator)
```

**The rule of dependencies.** An arrow points only downward or inward: clients know the core; the core knows the ports; adapters know the ports. The core never names an adapter, and no adapter names another. Only `rehearse-cli`, the binary, knows everything, because it is where the adapters are handed to the core (the composition root). `cargo xtask check` reads the workspace's dependency graph and fails on an arrow that breaks the rule, so the rule is kept by a machine and not by memory.

## The Crates

Flat under `crates/`, each named `rehearse-…`, each one job:

| Crate | Holds | Depends on |
| --- | --- | --- |
| `rehearse-protocol` | What crosses the socket to a driver in an app: messages, elements, abilities, error codes. Data only, no I/O. Its `vectors/` are the examples both languages test against | — |
| `rehearse-flow` | What a person writes: flows, the workspace, selectors, the list of steps and each step's arguments. Reads YAML and validates. No I/O beyond the text it is given | — |
| `rehearse-process` | Starting programs with no shell between, finding them as a flow names them, and ending them with everything they started; on Windows, named pipes only their user may open; a browser started with its DevTools protocol on two pipes, and the connection over them | — |
| `rehearse-ports` | The contracts: `Driver`, `Hub`, `Device`, `Sink`; the events; fakes of each for tests; and the suite every driver must pass | protocol, flow |
| `rehearse-core` | The engine: a run's lifecycle, the step pipeline, matching selectors, waiting, variables, setup commands | ports, flow, protocol, process |
| `rehearse-remote` | Adapter. The socket that drivers in apps dial, the JSON-RPC over it, and a `Driver` that stands for each connected app | ports, protocol |
| `rehearse-platform-desktop` | Adapter. This machine as a `Device`: starting an app with its environment, its data folders, its processes; the outside drivers of Windows (UI Automation, `system.rs`), macOS (the accessibility API, `ax.rs`) and the web | ports, flow, protocol, process |
| `rehearse-platform-android` | Adapter. An `adb` device as a `Device` (installing, clearing, permissions, starting with the run's settings, opening ports, its log, its animations off and back, its screen lock), what it changes written to disk first so a killed run can be put back (`undo.rs`); its users, for a flow of several people, and the lock screen between them (`people.rs`); and, in `system.rs`, UIAutomator as its outside `Driver` | ports, flow, protocol, process |
| `rehearse-platform-ios` | Adapter. A booted iOS simulator as a `Device`, through `xcrun simctl` (installing, clearing, permissions, starting with the run's settings in its environment, its output, dark mode, its place, video), with what it changes written to disk first (`changes.rs`); a wired iPhone, through `devicectl` (`iphone.rs`), its video through a small Swift program carried as source (`screen/`, `screen.rs`); the outside driver of both (`system.rs`) talks to Rehearse's XCUITest runner (`runner/`, carried as source and built with Xcode on first use, `runner.rs`), on an iPhone through `usbmuxd` (`usbmux.rs`) | ports, flow, protocol, process |
| `rehearse-results` | Adapter. `Sink`s that turn the core's events into `run.json`, `events.jsonl`, `junit.xml`, `report.html`, failure bundles and guides (`guide.rs`); a video guide's scenes and their timing (`storyboard.rs`), and the page that draws them (`video/`: the engine, and a style sheet per look); and past runs read back from them (`history.rs`) | ports, protocol |
| `rehearse-video` | An MP4 from frames (OpenH264), and from a page that draws itself by time, taken in this machine's Chrome or Edge; a page printed to a PDF; a video's sound, mixed and encoded in the same browser (`sound.rs`) | process |
| `rehearse-voice` | A guide's words spoken: by ElevenLabs, Google, a server that speaks OpenAI's speech API, or the machine's own voice; and each line kept so it is made once | — |
| `rehearse-host` | Client. The session host: a session served on a local socket only its user can open, the client that reaches it, and the `session.json` files, and this user's index of them, that let commands find it. In `studio/`, Studio's server: the page, and what it may ask, over HTTP on this machine; the binary hands it a `Bench` (flow files, devices, past runs) | core, flow, ports, process, protocol |
| `rehearse-mcp` | Client. The MCP server over stdio: its tools, each a call into a session or a run; the binary hands it a `Workbench` (flows, devices, sinks) | core, flow, ports, protocol |
| `rehearse-cli` | The `rehearse` binary: reads the command, builds the core with its adapters, prints | everything |
| `rehearse-fake-app` | For tests, never shipped: a program that reads its launch settings and dials in exactly as an app with the driver does, serving the contract app, and can crash, hang or speak another version on cue | protocol, ports |
| `xtask` | The repo's own chores, in Rust so they run the same on every OS: `cargo xtask check`, `deps`, `driver` and `studio` | — |

Outside `crates/`, the Dart driver `packages/flutter_driver` (see The Driver in the App).

The "Depends on" column is `ALLOWED` in `xtask/src/main.rs`; `cargo xtask deps` fails when the code and that table disagree. New crates follow the same names: `rehearse-platform-<name>` for a platform, `rehearse-<client>` for a client.

**A platform is one crate.** Everything about Android (how to install, start, read the system's tree, take the device's picture) lives in `rehearse-platform-android` and nowhere else. A new platform is a new crate and one line in the binary.

**Why ports are their own crate.** If the contracts lived in the core, every adapter would depend on the core and be rebuilt whenever the engine changed; and an adapter could reach into the engine. Apart, the contracts change rarely, adapters build in parallel, and a contract is the only thing an adapter can see.

## The Repo

```
Cargo.toml                    # the workspace: members, shared dependency versions, shared lints
rust-toolchain.toml           # stable Rust, with rustfmt and clippy
rustfmt.toml, clippy.toml     # formatting, and test code's leave to unwrap
crates/                       # as the table above
xtask/
packages/
  flutter_driver/             # the Dart package rehearse_driver, inside a Flutter app (MPL-2.0)
    lib/rehearse_driver.dart  #   the one public library
    lib/src/                  #   see The Driver in the App
    android/                  #   its Android part (Kotlin)
    test/
    example/                  #   a real app and the flows that test the driver end to end
studio/                       # Studio's page: React and TypeScript, no Rust
  src/flow/yaml.ts            #   where a flow's steps are in its text, a step added or written
  src/demo/                   #   a made-up app, for `pnpm dev` with no server; never in the built page
  dist/                       #   the built page, committed, which rehearse-host carries
docs/
  DESIGN.md                   # what Rehearse does
  ARCHITECTURE.md             # this
```

- **One workspace.** A single `Cargo.toml` at the root names the members and holds every dependency's version once (`[workspace.dependencies]`) and the lints once (`[workspace.lints]`), so crates can't disagree.
- **The licence line is the folder line.** Everything under `packages/` is MPL-2.0 and is compiled into people's apps; everything else is AGPL-3.0. Nothing under `packages/` may import from outside it.

## Inside the Core

```
rehearse-core/src/
  api.rs          # the one way in: Engine, RunOptions, RunSummary
  session.rs      # a session: the run held open, taking steps one at a time
  assist.rs       # a model's help with a flow, and what it may do by itself
  view.rs         # the compact tree, refs, and the selector written for a ref
  run.rs          # a flow's lifecycle: variables, device, setup, launch, dial-in, steps, teardown, the end
  pipeline.rs     # what happens around every step; waiting for a selector; the failure bundle
  steps/          # how each verb is carried out, a file per family (gesture, input, look, other, app, system), as in rehearse-flow
  select.rs       # matching selectors against a tree, nearest matches, describing an element
  texts.rs        # the app's translation files, for `t`
  script.rs       # QuickJS: one runtime a flow, a context an evaluation, a time and a memory limit
  vars.rs         # variables and `${…}`
  setup.rs        # commands, ready checks, the processes they start
  bus.rs          # carries events to sinks, masking secrets first
```

The event types are in `rehearse-ports` (`events.rs`), since sinks are adapters and may not depend on the core; the bus that carries them is the core's.

### One Way In

Every client uses the same calls, and nothing else of the core is public:

```rust
let engine = Engine::new(hub, devices);                    // built once, in the binary
let summary = engine.run_flows(&flows, &options, &mut bus).await;

let session = engine.start_session(source, options, bus).await?;   // rehearse session start, start_app
session.step(step).await?;                                      // rehearse do, the step tool
session.tree(app).await?;                                       // compact lines, each element with its ref
session.screenshot(app, device).await?;
session.steps().await?;                                         // the record, as a flow
session.inspect(app, seen).await?;                              // Studio: the screen as data, with its picture
session.vars().await?;
session.for_model(app, texts).await?;                           // the same, secrets covered, for a model
session.step_for_model(step).await?;                            // only what a model may take by itself
session.stop().await;
```

What it takes and gives is plain data that can be written as JSON, so another client passes the same requests and answers without adding a meaning of its own, and the clients cannot drift apart. A session is the run `run_flows` makes, held by a task that owns it and takes commands over a channel: stopped before its steps, then taking them one at a time through the same pipeline, and ending through the same `finish`. Dropping every handle to it ends it as `stop` would. `view.rs` gives a session its compact tree, its refs, and the selector a ref is written as.

### A Run Is a Line of Phases

`read → choose → prepare → install → setup → launch → dial in → steps → teardown`, as DESIGN.md's How a Run Works lists them. Each phase takes what the last one produced and gives what the next one needs, so a phase can't run before its inputs exist.

**Everything that is done is undone at one end.** Whenever a phase changes the world (starts a process, forwards a port, sets a device's lock, turns animations off), what undoes it is kept: the apps' `Running` handles, the processes setup started, the ports opened, the device's own list of shell lines that put it back. The end of a run, whether it passed, failed, was cancelled or hit an error halfway through setup, is one function (`FlowRun::finish`): stop the apps, then what setup started, in reverse, close the ports, and have the device restore what it changed. There is no separate path for each way of ending, so there is no way of ending that leaves a server running.

### Every Step Goes Through One Pipeline

What all steps share is done once, around them, never inside them:

```
 when: holds?  →  allowed?  →  which app (on:, or `system`)  →  settle  →  [ the verb ]  →  record the event
     │                                                                        │
     └ skipped                                    optional: failure → warned ─┘      label, secrets, timing, screenshot
```

A verb's own file therefore says only what is its own. `tap` is: find one element, tap it. It does not know about `when`, `timeout`, `optional`, screenshots or events. A new key that applies to every step is one new stage in the pipeline and no change to any verb.

Finding is shared too. A verb asks the pipeline's context for its element:

```rust
// rehearse-core/src/steps/gesture.rs: the whole of tap
pub(super) async fn tap(run: &mut FlowRun<'_>, step: &Step, a: &Tap) -> StepResult {
    let (node, point, element) = target(run, step, &a.selector, a.point).await?; // waits, within the step's timeout
    act(run, step, Action::Tap { node, point }).await?;
    Ok(Done { element, ..Done::default() })
}
```

`FlowRun::wait_for` (in `pipeline.rs`) is where waiting, `no_match` with its nearest matches, and `several_match` live, once, for every verb.

**The device's screens are an app.** A `system:` step runs the step it holds on the app the core calls `system`, whose driver is the device's outside one, made the first time a step needs it. So every verb, the pipeline, the failure bundle and the screenshot work on the system's screens with no code of their own; `system: pin` is the one thing the device does itself (`Device::enter_pin`).

### Events Are the Only Output

The core does not write files or print. It emits events (`RunStarted`, `FlowStarted`, `StepStarted`, `Log`, `StepFinished`, `FlowFinished`…), in order, on one bus. Everything a person or a program sees is a subscriber:

| Subscriber | Makes |
| --- | --- |
| `events.jsonl` sink | Each event as a line, as it happens |
| `run.json` sink | The same events folded into one document at the end |
| JUnit, HTML, bundle sinks | Their files |
| The CLI | Progress for a person, or the lines themselves with `--json` |

So `events.jsonl` and `--json` cannot disagree (they are the same stream), `run.json` cannot hold what the events did not say, and a new report is a new subscriber that the core never hears about.

### Doing Several Things at Once

The core is asynchronous (Tokio). Steps are taken one at a time, in order. Beside them run small tasks that each own one thing and are spoken to by message: one per driver connection (its socket, its logs), one per process being watched or log being followed. Nothing is shared by lock where a message will do. A run can be cancelled, and every wait in the core gives way to it.

Time is Tokio's, so tests stop the clock and step it: a test of "the step fails after 10 seconds" takes no seconds.

## The Contracts

Each is small on purpose: the less a contract asks, the cheaper the next adapter.

```rust
/// What touches an app. One per connected app; one per device for the system's own screens.
pub trait Driver: Send + Sync + Debug {
    fn hello(&self) -> &Hello;                                    // abilities, actions, platform, language
    async fn tree(&self) -> Result<Tree, DriverError>;            // elements, each with a node handle
    async fn act(&self, action: Action) -> Result<(), DriverError>;   // on a node, or at a point
    async fn settle(&self, budget: Duration) -> Result<bool, DriverError>;
    async fn screenshot(&self) -> Result<Vec<u8>, DriverError>;   // a PNG
    async fn screenshot_at(&self, scale: f64) -> Result<Shot, DriverError>;   // sharper where it can be; says how much
    async fn reveal(&self, node: NodeId) -> Result<bool, DriverError>;   // scrolled to as a tap does; did it move
    async fn set_network(&self, online: bool) -> Result<(), DriverError>;
    async fn ping(&self) -> Result<(), DriverError>;
    async fn choose_files(&self, node: NodeId, files: &[PathBuf]) -> Result<(), DriverError>;   // the browser's only
    async fn hold_chooser(&self, at: Option<NodeId>, wait: Duration, opening: Opening<'_>) -> Result<bool, DriverError>;   // a tap, also another driver's; did it open a chooser
    async fn answer_chooser(&self, files: &[PathBuf]) -> Result<(), DriverError>;   // the one held back; no files close it
    async fn person_acts(&self) -> Result<(), DriverError>;   // told to a browser before the app's own driver taps
    fn events(&self) -> broadcast::Receiver<DriverEvent>;        // changed, log, error, lifecycle
    fn is_connected(&self) -> bool;
}

/// Where inside drivers connect: an address and a token, and the driver for each app's name once it has said hello.
pub trait Hub: Send + Sync + Debug {
    fn endpoint(&self) -> Endpoint;
    async fn wait_for(&self, name: &str, timeout: Duration) -> Result<Arc<dyn Driver>, DriverError>;
    async fn forget(&self, name: &str);
}

/// Where apps run: this desktop, an Android device.
pub trait Device: Send + Sync + Debug {
    fn platform(&self) -> &str;
    fn serial(&self) -> Option<&str>;                                     // an Android device's; none for this machine
    fn can_run(&self, app: &AppSpec) -> bool;
    async fn clear_state(&self, app: &AppSpec, base: &Path) -> Result<(), DeviceError>;
    async fn launch(&self, app: &AppSpec, launch: &Launch) -> Result<Box<dyn Running>, DeviceError>;
    // Each of these has a default a desktop keeps:
    async fn open_ports(&self, ports: &[u16]) -> Result<(), DeviceError>;  // Android: adb reverse
    async fn close_ports(&self, ports: &[u16]);
    async fn prepare(&self, spec: &DeviceSpec) -> Result<(), DeviceError>; // the screen lock `devices:` declares
    async fn system_driver(&self) -> Result<Arc<dyn Driver>, DeviceError>; // for `system:` steps
    async fn enter_pin(&self, pin: &str) -> Result<(), DeviceError>;
    async fn restore(&self);                                               // puts back what prepare and the outside driver changed
    fn drops(&self) -> u64;                                                // how often its connection dropped: a flow cut off runs again
    async fn open_link(&self, app: &AppSpec, running: Option<&dyn Running>, link: &str) -> Result<(), DeviceError>;
    async fn kill_app(&self, app: &AppSpec, running: &dyn Running) -> Result<(), DeviceError>; // default: a stop
    async fn set_permissions(&self, app: &AppSpec, answers: &BTreeMap<String, Permission>) -> Result<(), DeviceError>;
}
```

A `Running` is an app that was started: it reports how it ended, hands over what it printed, and stops its whole process tree.

**Drivers are thin; the core decides.** A driver reports what is on screen and does as it is told. It does not match selectors, wait, retry, or resolve translation keys: the core does, in `select.rs`, once, in Rust, the same for every driver. This is the choice that keeps the cost of a driver low. Without it, every rule about selectors (what `text` matches, what `below` means, which element is "nearest") would be written again in each driver's language and would drift; with it, a driver is a tree and a handful of actions, and a rule is fixed in one file.

**Abilities, not platform checks.** A driver and a device each say what they can do. A step says what it needs. The pipeline compares the two before the step starts, and a step that can't run fails as `unsupported`, by name. The core holds no `if android`. When a platform gains an ability, its steps start working with no change anywhere else.

**Reached through `dyn`.** Which drivers and devices exist is only known when a flow is read, and a run holds several kinds at once, so the core holds them as `Arc<dyn Driver>` and `Arc<dyn Device>`. The core is not generic over them: generics here would buy nothing a person could measure and would cost build time and readable errors.

**One suite for every implementation.** `rehearse-ports` carries a set of tests written against the contract alone (`suite.rs`): given the contract app, `act` does this; `settle` returns within its budget; a node that has gone answers `stale_ref`. The remote driver runs it over a real socket against the fake app, and the desktop device runs it on an app it launched. A new driver is done when the suite passes.

## Steps: One List

Every step verb is declared once, in `rehearse-flow/src/step.rs`:

```rust
steps! {
    "tap" => Tap, "doubleTap" => DoubleTap, "longPress" => LongPress, "swipe" => Swipe, "scroll" => Scroll,
    "setText" => SetText, "type" => Type, "erase" => Erase, "key" => Key,
    "see" => See, "notSee" => NotSee, "read" => Read, "screenshot" => Screenshot, "wait" => Wait,
    "network" => Network, "run" => Run, "repeat" => Repeat, "retry" => Retry, "flow" => FlowStep,
    "launch" => Launch, "stop" => Stop, "kill" => Kill, "clearState" => ClearState, "openLink" => OpenLink,
    "back" => Back, "permissions" => Permissions, "system" => System,
}
```

Each name is a struct holding the verb's arguments, in a file per family (`rehearse-flow/src/steps/gesture.rs`, `input.rs`, `look.rs`, `other.rs`, `reuse.rs`, `app.rs`, `system.rs`), with how it is read from YAML and written back:

```rust
// rehearse-flow/src/steps/input.rs
/// Replaces a field's text.
pub struct SetText {
    pub selector: Selector,
    /// The text to put in the field.
    pub to: Text,
}
impl StepArgs for SetText {
    fn parse(v: Value) -> Result<Self, String> {
        let (selector, a): (Selector, ToArgs) = split(v, &["to"])?;   // a step's arguments are never selector keys
        need_selector(&selector, "setText")?;
        Ok(SetText { selector, to: a.to })
    }
    fn to_value(&self) -> Result<Value, String> { join(&self.selector, &ToArgs { to: self.to.clone() }) }
}
```

From that one list the macro makes the `StepKind` type the rest of the code matches on, the parser, and the list of verbs errors offer. A verb with no file in `rehearse-core/src/steps/` does not compile, because the match that carries steps out would have a gap. Whatever else must agree with the list (a schema, a client's commands) is made from it too, never written beside it by hand.

That is the pattern (a step is a command object; the list is the registry). The list is closed on purpose: it is a Rust `enum`, checked by the compiler, not a table that plugins add to at run time. People extend flows with `repeat`, `retry` and `run:`, which need no plugin system.

## The Driver in the App

`packages/flutter_driver` mirrors the same ideas at a smaller size. It depends on Flutter's widgets layer and nothing else, Material included:

```
lib/rehearse_driver.dart      # the public library: RehearseDriver.run, RehearseDriver.network, and nothing else
lib/src/
  driver.dart                 # the composition: reads the launch settings, runs the app in its zone, the method table
  launch.dart                 # where to dial: REHEARSE_* arguments, else the environment; this machine only
  connection.dart             # the socket and JSON-RPC: requests answered side by side, sends kept in order
  protocol.dart               # the messages, as in rehearse-protocol: data only
  surface.dart                # the app as seen and touched: semantics into elements, pointer, text, keys, scroll,
                              #   settling, the picture
  keys.dart                   # `ctrl+s` into key events
  network.dart                # the offline switch: the socket gate and the proxy gate
  android_launch.dart         # on Android, the run's settings from the driver's Android part
  errors.dart
android/                      # the Android part (Kotlin): the run's settings from the launching intent, which a
                              #   release build hands Dart only through native code
test/                         # the shared vectors, and each part on its own
example/                      # a real app, and the flows that test the driver end to end
```

- **The compiler keeps the tables whole.** An action is a sealed class in `protocol.dart`, and `Surface.act` switches over it with no default, so an action the protocol gains does not build until the driver can carry it out: the same guarantee as Rust's `enum`. The actions `hello` lists come from the same place.
- **Waiting is handed in.** `Surface` takes how to wait and what time it is. The driver waits on the clock; the unit tests pass `tester.pump`, so frames are drawn while an action waits and the whole of `Surface` is tested on a real widget tree.
- **One platform API.** The driver uses `dart:io`, which desktops and Android share; a platform difference would go behind a conditional import in `launch.dart`, `network.dart` and `connection.dart` only.
- **Dart, but for one thing.** The Android part is the only native code: about sixty lines that read the launching intent's extras. Everything else is the same Dart on every platform.
- **Thin.** No selector matching, no waiting for a selector, no flow knowledge. It is as small as it can be because it is the one part that ships inside other people's apps, and because each further in-app driver must repeat it.
- **Both ends tested against the same examples.** Each file in `crates/rehearse-protocol/vectors/` is a message as JSON with what it means. Rust and Dart both read every file: what one writes, the other must read as the same thing.
- **Tested twice.** `flutter test` for the parts; then `cargo xtask driver` builds `example/` for this desktop (and an APK, with an Android device attached) with the driver in it and runs Rehearse's flows against it, through `crates/rehearse-cli/tests/flutter.rs`, so the two halves are tested together as people use them.

**The protocol is the plug-in line.** An inside driver for another framework is a package, in any language, that dials the socket and speaks `rehearse/1`. It needs no change to Rehearse and no Rust. That is the only extension point for third parties, and it is deliberate: a wire protocol can be versioned and tested from outside, where loaded libraries or scripts inside the runner could not.

## Contracts That Outlive a Release

Three things are read by code Rehearse does not ship with, so each carries a version and rules for changing:

| Contract | Version | Rule |
| --- | --- | --- |
| The protocol | `rehearse/1` | New methods, actions and fields may be added; a driver says what it has through abilities; a reader ignores what it doesn't know. Anything else is `rehearse/2`, and the runner speaks both for a time |
| Flows and the workspace | The keys they take | New keys may be added. A key that isn't known is an error, not ignored, so a misspelling is caught. A key is never given a new meaning |
| Results | `rehearse-results/1` | Fields may be added; readers ignore what they don't know |

Strict where people write (flows), lenient where programs read (results, the protocol).

## Patterns: Used, and Left Out

| Pattern | Where | Why |
| --- | --- | --- |
| Ports and adapters | The whole | Growth is new adapters around a fixed core |
| Composition root | `rehearse-cli` | One place knows which adapters exist; no global state, no registry found at run time |
| Command, with a registry | Steps | One list feeds the type, the parser and the errors |
| Pipeline | Around each step | What is common is written once; verbs stay a few lines |
| Strategy | `Driver`, `Device` | The same step on any platform |
| Capability negotiation | Abilities | No platform checks in the core; partial drivers are welcome |
| Event stream, with subscribers | Results, the CLI's output | Outputs are added without touching the engine, and can't disagree |
| Facade | `api.rs` | Clients can't reach past it, so they can't drift |
| One end for every ending | The run | Every way of ending cleans up the same way |
| Tasks that own their state | Connections, processes | No locks to get wrong |

Left out, on purpose:

- **Plugins loaded at run time** (shared libraries, WebAssembly). The protocol already lets anyone add a driver, and flows already compose. A plugin API would be another contract to keep stable, for no need anyone has yet.
- **A dependency-injection framework.** The binary builds the core by calling constructors.
- **A core generic over its adapters.** See Reached through `dyn`.
- **A contract for everything.** A port exists where there are, or will be, several implementations. The script engine is one too: QuickJS, behind `script.rs`. YAML and the file system have one each; the core uses a library directly and tests against a temporary folder.
- **Shared mutable state.** No singletons, no statics that change. What a function needs, it is given.

## Practices

**Errors.**
- Each library crate has its own error type; the binary alone uses a catch-all. A library never panics on input: no `unwrap` on anything that came from a file, a socket or a device (a lint enforces it).
- Every error a person can cause carries the code DESIGN.md lists and says what to do next. Errors in a flow point at the line.
- An adapter turns its own failures into the contract's errors at its edge. `adb`'s wording never reaches the core as anything but a message.

**Tests, from most to fewest.**
1. *The core against fakes.* `rehearse-ports` has a fake driver (the contract app, which changes on cue and can be made slow, hung or crashed) and a fake device (with an outside driver when a test gives it one). Every step, every pipeline stage, every way a run can end is tested this way, in milliseconds, on any machine, with no app. This is where most tests live, and it is possible only because the core knows no adapter.
2. *Each adapter against its contract*, by the shared suite, and by unit tests of what it parses (`adb`'s answers, UIAutomator's XML).
3. *The example's flows*, on this desktop and an Android emulator: few, slow, and the proof that the pieces meet.

**Code.**
- `unsafe` is denied everywhere by the workspace's lints. Code that must call the operating system directly allows it in one module, saying why at each use: today in `rehearse-process`: one call that stops Windows passing a caller's pipes to a session host it starts, the few that find an app's window and resize it for the `window` step, and those that make the session host's pipe with an access list naming only its user and the system, and those that hand a browser the pipes its DevTools protocol runs over.
- Public items are few: a crate's `lib.rs` re-exports what it offers, and the rest is private. What is not public can be changed freely.
- Formatting and lints are the workspace's, and warnings fail `cargo xtask check`.
- Dependencies are added with care: each is code to audit and a licence to check. Their versions are named once, in the root `Cargo.toml`; `Cargo.lock` is committed.
- Test code may `unwrap` and `panic`; each test file and test module says so with an `allow` at its top, and nothing else does.

**Security**, where DESIGN.md's rules live in the code, each in one place:
- *Commands* are lists with no shell (`rehearse-process`), and every page and XML file escapes all text.
- *Paths a flow names* stay inside the results folder: a screenshot's name is checked when the flow is read, and `ArtifactSink` refuses any path with `..`, a root or a drive. Folders to delete pass `refuse_to_clear` in `rehearse-platform-desktop` first.
- *Secrets* are masked in one place: the bus, before any subscriber sees an event. A sink cannot forget to.
- *The run's token* is made and compared in one place, `rehearse-remote`'s hub, in constant time.
- *Whether a step may start a program* is one stage of the step pipeline, before the verb, reading `RunOptions::allow_commands`; `rehearse-mcp` sets it from `--allow-commands`, and refuses flows written in a call that would start one. No verb checks for itself.
- *The host's socket* is made in one place per OS, `rehearse-host`'s `endpoint.rs`: on Unix inside a folder created with its permissions, never given them after; on Windows with an access list naming only its user and the system (`rehearse-process`'s `pipe.rs`), on every instance.

**Changes.**
- A change touches one crate where it can. A change to a contract (a port, the protocol, the flow format) is its own pull request, with the reason written down.
- Commits name what they touch, as CONTRIBUTING.md shows: `fix(core): …`, `feat(platform-android): …`.
- `cargo xtask check` is what a change must pass, and CI (`.github/workflows/ci.yml`) runs it on Linux, Windows and macOS, with `cargo deny` (`deny.toml`). `cargo xtask driver` is the Dart side: it needs Flutter, and runs the driver's tests and the example app's flows; CI runs it on each desktop, and the Android flows on an emulator.

## How to Add…

**A step.**
1. `rehearse-flow/src/steps/<family>.rs`: its arguments, how they are read and written back. Add its name to `steps!` in `step.rs`, and to `needs_app` if it doesn't touch an app.
2. `rehearse-core/src/steps/<family>.rs`: how it is carried out, and an arm in `steps/mod.rs`. The build fails until this exists.
3. Tests: reading it in `rehearse-flow/tests/flows.rs` (and its errors), running it in `rehearse-core/tests/engine.rs` against the fake driver.

**An action a driver must perform** (a step needs something no existing action does).
1. `rehearse-protocol`: the action, and a vector for it.
2. `packages/flutter_driver/lib/src/protocol.dart`: the action as a class of the sealed `Action`; the build then fails until `Surface.act` in `surface.dart` carries it out, with a test in `test/surface_test.dart`.
3. The same in each outside driver that can do it. Those that can't don't claim it, and the step is `unsupported` there.
4. A case in the shared suite.

**A platform.**
1. `crates/rehearse-platform-<name>/`: implement `Device`; pass the suite.
2. An outside driver, if the platform has a tree to read: implement `Driver` in the same crate, and return it from `Device::system_driver`.
3. One line in `rehearse-cli` to hand it to the core, and its row in `ALLOWED`.

**A driver inside another framework.** A package that dials the socket and speaks the protocol, tested with the vectors. No change in this repo beyond listing it.

**A client.** A crate that depends on `rehearse-core` and calls `api.rs`, as `rehearse-mcp` and `rehearse-host` do; what only the binary knows (devices, sinks, the workspace) it is handed, as `rehearse-mcp` is handed its `Workbench`.

**A report.** A `Sink` in `rehearse-results`, and a line where sinks are chosen.

**A selector key.** The field in `rehearse-flow`'s `Selector` (and in `Selector::KEYS`), and its rule in `rehearse-core/src/select.rs`. No driver changes, because drivers don't match.
