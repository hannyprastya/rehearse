# Rehearse: architecture

[DESIGN.md](DESIGN.md) says what Rehearse does. This says how its code is shaped, so that what is added later goes in one place and breaks nothing else.

Status: design, before v0.1.

## What Will Be Added

Rehearse will grow along a few lines, for years. The architecture is chosen for these, and each has one home:

| To add | Where it goes | What stays untouched |
| --- | --- | --- |
| A step (`location`, `video`, `ai`…) | One entry in the list of steps, and one file that carries it out | Every driver, every client, the schema and the docs (they are made from the list) |
| A platform (iOS simulators, the web) | One crate that implements the device contract | The core, every step |
| A driver (another framework inside the app; an operating system's own tree outside it) | An inside driver: a package that speaks the protocol. An outside driver: in its platform's crate | The core, every step, every flow |
| A client (Studio, an editor plug-in) | One crate that calls the core's API | The core |
| A kind of result (another report, a live view) | One subscriber to the core's events | The core, the other results |
| Something scripts can use (`random`) | One module in the script crate | The engine, the flows |
| A model provider for `ai:` steps | One adapter behind the judge contract | The step |

If adding one of these means editing a second place by hand, the architecture has a fault, and the fault is fixed before the thing is added.

## The Shape: a Core, with Ports and Adapters

The core knows how to run a flow, and knows nothing about Flutter, `adb`, WebSockets, JUnit or MCP. Where it needs the outside world it names a contract (a port: a Rust trait), and each piece of the outside world is an adapter that fulfils it. This is the pattern usually called ports and adapters, or hexagonal architecture, and it fits because Rehearse's whole future is more adapters around one unchanging idea: take a step, on an app, and say what happened.

```
                        clients (they call the core)
          ┌──────────────┬──────────────┬───────────────┐
      rehearse-cli   rehearse-mcp   rehearse-host    (Studio)
          └──────────────┴──────┬───────┴───────────────┘
                                ▼
                    ┌───────────────────────┐
                    │     rehearse-core     │   runs flows: lifecycle, steps,
                    │                       │   selectors, variables, events
                    └───────────┬───────────┘
                                ▼ contracts
                    ┌───────────────────────┐
                    │    rehearse-ports     │   Driver · Device · ScriptEngine ·
                    └───────────┬───────────┘   Sink · Judge
                                ▲ fulfilled by
   ┌──────────────┬─────────────┼───────────────┬────────────────┬──────────────┐
 rehearse-     rehearse-     rehearse-       rehearse-        rehearse-      (later:
 remote        platform-     platform-       script           results        platform-ios,
 (drivers in   desktop       android         (JavaScript)     (run.json,     platform-web,
 the app)                    (adb,                            junit, html)   ai)
                             UIAutomator)
```

**The rule of dependencies.** An arrow points only downward or inward: clients know the core; the core knows the ports; adapters know the ports. The core never names an adapter, and no adapter names another. Only `rehearse-cli`, the binary, knows everything, because it is where the adapters are handed to the core (the composition root). `cargo xtask check` reads the workspace's dependency graph and fails on an arrow that breaks the rule, so the rule is kept by a machine and not by memory.

## The Crates

Flat under `crates/`, each named `rehearse-…`, each one job:

| Crate | Holds | Depends on | Built |
| --- | --- | --- | --- |
| `rehearse-protocol` | What crosses the socket to a driver in an app: messages, elements, abilities, error codes. Data only, no I/O. Its `vectors/` are the examples both languages test against | — | Yes |
| `rehearse-flow` | What a person writes: flows, the workspace, selectors, the list of steps and each step's arguments. Reads YAML, validates, and (later) produces the JSON Schemas. No I/O beyond the text it is given | — | Yes |
| `rehearse-process` | Starting programs with no shell between, finding them as a flow names them, and ending them with everything they started | — | Yes |
| `rehearse-ports` | The contracts: `Driver`, `Hub`, `Device`, `Sink` (later `ScriptEngine`, `Judge`); the events; fakes of each for tests; and the suite every driver must pass | protocol, flow | Yes |
| `rehearse-core` | The engine: a run's lifecycle, the step pipeline, matching selectors, waiting, variables, setup commands; later `http` and accounts, sessions, the record of steps | ports, flow, protocol, process | Yes |
| `rehearse-remote` | Adapter. The socket that drivers in apps dial, the JSON-RPC over it, and a `Driver` that stands for each connected app | ports, protocol | Yes |
| `rehearse-platform-desktop` | Adapter. This machine as a `Device`: starting an app with its environment, its data folders, its processes | ports, flow, protocol, process | Yes |
| `rehearse-platform-android` | Adapter. An `adb` device as a `Device` (installing, clearing, starting with the run's settings, opening ports, its log, its animations off and back); its screen lock and the permissions an app's block lists; and, in `system.rs`, UIAutomator as its outside `Driver` | ports, flow, protocol, process | The device: yes, tested on an emulator. The outside driver: not yet |
| `rehearse-script` | Adapter. The JavaScript engine as a `ScriptEngine`, and what scripts are given (`output`, `http`, `json`, `console`) | ports | Not yet |
| `rehearse-results` | Adapter. `Sink`s that turn the core's events into `run.json`, `events.jsonl`, `junit.xml`, `report.html` and failure bundles | ports, protocol | Yes |
| `rehearse-host` | Client. The session host: the core's API served on a local socket, and the small client the CLI uses to reach it | core | Not yet |
| `rehearse-mcp` | Client. The core's API as MCP tools | core | Not yet |
| `rehearse-cli` | The `rehearse` binary: reads the command, builds the core with its adapters, prints | everything | `test`, `check` |
| `rehearse-fake-app` | For tests, never shipped: a program that reads its launch settings and dials in exactly as an app with the driver does, serving the contract app, and can crash, hang or speak another version on cue | protocol, ports | Yes |
| `xtask` | The repo's own chores, in Rust so they run the same on every OS: `cargo xtask check`, `deps` and `driver` now; `schema`, `docs`, `release` later | — | `check`, `deps`, `driver` |

Outside `crates/`, the Dart driver `packages/rehearse_driver` (see The Driver in the App) is built: run against its example app on Windows and on an Android emulator; macOS and Linux builds are still to be run.

The "Depends on" column is `ALLOWED` in `xtask/src/main.rs`; `cargo xtask deps` fails when the code and that table disagree.

Later crates follow the same names: `rehearse-platform-ios`, `rehearse-platform-web`, `rehearse-platform-windows` (when Windows gains an outside driver), `rehearse-ai`.

**A platform is one crate.** Everything about Android (how to install, start, bring forward, read the system's tree, take the device's picture) lives in `rehearse-platform-android` and nowhere else. A new platform is a new crate and one line in the binary.

**Why ports are their own crate.** If the contracts lived in the core, every adapter would depend on the core and be rebuilt whenever the engine changed; and an adapter could reach into the engine. Apart, the contracts change rarely, adapters build in parallel, and a contract is the only thing an adapter can see.

## The Repo

```
Cargo.toml                    # the workspace: members, shared dependency versions, shared lints
rust-toolchain.toml           # stable Rust, with rustfmt and clippy
rustfmt.toml, clippy.toml     # formatting, and test code's leave to unwrap
deny.toml                     # later: which licences and sources dependencies may have
crates/                       # as the table above
xtask/
packages/
  rehearse_driver/            # the Dart driver (MPL-2.0), published to pub.dev
    lib/rehearse_driver.dart  #   the one public library
    lib/src/                  #   see The Driver in the App
    test/
    example/                  #   a real app and the flows that test the driver end to end
studio/                       # Studio's page (v0.3): built into the binary by rehearse-host
schema/                       # flow, workspace and results schemas: made by `cargo xtask schema`, committed
skills/rehearse/SKILL.md      # the skill agents read
examples/
  shop/                       # a till app, its server, and its flows
  team/                       # two apps, their server, and their flow
docs/
  DESIGN.md                   # what Rehearse does
  ARCHITECTURE.md             # this
  decisions/                  # one short file per decision that was argued over: what, why, what was turned down
.github/workflows/            # CI: check, the examples' flows per OS, release
```

- **One workspace.** A single `Cargo.toml` at the root names the members and holds every dependency's version once (`[workspace.dependencies]`) and the lints once (`[workspace.lints]`), so crates can't disagree.
- **Made files are committed and checked.** The schemas and the tables in the docs that list steps are made from the code. CI makes them again and fails if they differ, so they are never stale and never edited by hand.
- **The licence line is the folder line.** Everything under `packages/` is MPL-2.0 and is compiled into people's apps; everything else is AGPL-3.0. Nothing under `packages/` may import from outside it. `deny.toml` keeps a dependency with an unfit licence out of either side.

## Inside the Core

```
rehearse-core/src/
  api.rs          # the one way in: Engine, RunOptions, RunSummary; later Session
  run.rs          # a flow's lifecycle: variables, device, setup, launch, dial-in, steps, teardown, the end
  pipeline.rs     # what happens around every step; waiting for a selector; the failure bundle
  steps/          # how each verb is carried out, a file per family (gesture, input, look, other), as in rehearse-flow
  select.rs       # matching selectors against a tree, nearest matches, describing an element
  texts.rs        # the app's translation files, for `t`
  vars.rs         # variables and `${…}`; later through the ScriptEngine
  setup.rs        # commands, ready checks, the processes they start
  bus.rs          # carries events to sinks, masking secrets first
  http/           # later: the http step, accounts
  record.rs       # later: the session's steps so far
```

The event types are in `rehearse-ports` (`events.rs`), since sinks are adapters and may not depend on the core; the bus that carries them is the core's.

### One Way In

Every client uses the same few calls, and nothing else of the core is public:

```rust
let engine = Engine::new(adapters);              // built once, in the binary
let report = engine.run_flows(paths, options).await?;      // rehearse test, run_flow

let session = engine.start_session(options).await?;        // rehearse session start, start_app
session.step(step).await?;                                 // rehearse do, the step tool, a click in Studio
session.tree(app).await?;
session.screenshot(app, of).await?;
session.steps_so_far();
session.stop().await?;
```

The requests and answers are plain data that can be written as JSON. `rehearse-mcp` passes them as tool calls; `rehearse-host` passes them over a local socket to `rehearse do`. Neither adds a meaning of its own, which is why the clients cannot drift apart.

### A Run Is a Line of Phases

`read → choose → prepare → install → setup → launch → dial in → steps → teardown`, as DESIGN.md's How a Run Works lists them. Each phase is a function that takes what the last one produced and returns what the next one needs, so a phase can't run before its inputs exist, and a session is simply a run that stops before `steps` and takes them one at a time.

**Everything that is done is written down to be undone.** Whenever a phase changes the world (starts a process, forwards a port, sets a device's lock, turns animations off, installs an app), it pushes the reverse onto the run's undo stack in the same breath. The end of a run, whether it passed, failed, was cancelled or hit an error halfway through setup, is one thing: run the stack backward. There is no separate path for each way of ending, so there is no way of ending that leaves a server running.

### Every Step Goes Through One Pipeline

What all steps share is done once, around them, never inside them:

```
 when: holds?  →  allowed?  →  which app (on:)  →  bring it forward  →  settle  →  [ the verb ]  →  record the event
     │                                                                     │
     └ skipped                                 optional: failure → warned ─┘      label, secrets, timing, screenshot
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

### Events Are the Only Output

The core does not write files or print. It emits events (`RunStarted`, `FlowStarted`, `StepStarted`, `Log`, `StepFinished`, `FlowFinished`…), in order, on one bus. Everything a person or a program sees is a subscriber:

| Subscriber | Makes |
| --- | --- |
| `events.jsonl` sink | Each event as a line, as it happens |
| `run.json` sink | The same events folded into one document at the end |
| JUnit, HTML, bundle sinks | Their files |
| The CLI | Progress for a person, or the lines themselves with `--json` |
| `rehearse-host` | A live feed for Studio |
| The recorder | The session's steps so far |

So `events.jsonl` and `--json` cannot disagree (they are the same stream), `run.json` cannot hold what the events did not say, and a new report is a new subscriber that the core never hears about.

### Doing Several Things at Once

The core is asynchronous (Tokio). Steps are taken one at a time, in order, by one task per session. Beside it run small tasks that each own one thing and are spoken to by message: one per driver connection (its socket, its pings, its logs), one per process being watched, one for the bus. Nothing is shared by lock where a message will do. Each run has one cancellation token; Ctrl-C, a deadline and `session stop` all cancel through it, and every wait in the core gives way to it.

Time is Tokio's, so tests stop the clock and step it: a test of "the step fails after 10 seconds" takes no seconds.

## The Contracts

Each is small on purpose: the less a contract asks, the cheaper the next adapter. `Driver`, `Hub`, `Device` and `Sink` are in `rehearse-ports` now; the first two as built:

```rust
/// What touches an app. One per connected app; one per device for the system's own screens.
pub trait Driver: Send + Sync + Debug {
    fn hello(&self) -> &Hello;                                    // abilities, actions, platform, language
    async fn tree(&self) -> Result<Tree, DriverError>;            // elements, each with a node handle
    async fn act(&self, action: Action) -> Result<(), DriverError>;   // on a node, or at a point
    async fn settle(&self, budget: Duration) -> Result<bool, DriverError>;
    async fn screenshot(&self) -> Result<Vec<u8>, DriverError>;   // a PNG
    async fn set_network(&self, online: bool) -> Result<(), DriverError>;
    async fn ping(&self) -> Result<(), DriverError>;
    fn events(&self) -> broadcast::Receiver<DriverEvent>;        // changed, log, error, lifecycle
    fn is_connected(&self) -> bool;
}

/// Where inside drivers connect: an address and a token, and the driver for each app's name once it has said hello.
pub trait Hub: Send + Sync + Debug {
    fn endpoint(&self) -> Endpoint;
    async fn wait_for(&self, name: &str, timeout: Duration) -> Result<Arc<dyn Driver>, DriverError>;
    async fn forget(&self, name: &str);
}
```

`Device` today has what a desktop needs (`platform`, `can_run`, `clear_state`, `launch`, and a `Running` that reports how it ended, hands over what it printed and stops its whole process tree) and what Android added: `open_ports` and `close_ports` (`adb reverse`), `prepare` (the screen lock `devices:` declares), `system_driver` (the outside driver, for `system:` steps), `enter_pin`, and `restore`, which puts back what `prepare` and the outside driver changed. Each has a default that a desktop keeps: no ports to open, and `system:` steps refused as `unsupported`, by name. It grows toward this sketch:

```rust
/// Where apps run: this desktop, an Android device, later a simulator, a browser.
pub trait Device: Send + Sync {
    fn platform(&self) -> Platform;
    fn abilities(&self) -> Abilities;
    async fn prepare(&self, want: &DeviceSetup, undo: &mut Undo) -> Result<(), DeviceError>;
    async fn install(&self, build: &AppBuild, undo: &mut Undo) -> Result<AppHandle, DeviceError>;
    async fn clear_state(&self, app: &AppHandle) -> Result<(), DeviceError>;
    async fn launch(&self, app: &AppHandle, with: &Launch) -> Result<Running, DeviceError>;
    async fn bring_forward(&self, app: &AppHandle) -> Result<(), DeviceError>;
    async fn stop(&self, app: &AppHandle, how: Stop) -> Result<(), DeviceError>;
    async fn reverse(&self, port: u16, undo: &mut Undo) -> Result<(), DeviceError>;
    fn outside_driver(&self) -> Option<Arc<dyn Driver>>;         // for `system:` steps
    // permissions, open_link, screenshot, logs: the same pattern
}
```

**Drivers are thin; the core decides.** A driver reports what is on screen and does as it is told. It does not match selectors, wait, retry, or resolve translation keys: the core does, in `select/`, once, in Rust, the same for every driver. This is the choice that keeps the cost of a driver low. Without it, every rule about selectors (what `text` matches, what `below` means, which element is "nearest") would be written again in each driver's language and would drift; with it, a driver is a tree and a handful of actions, and a rule is fixed in one file.

**Abilities, not platform checks.** A driver and a device each say what they can do. A step says what it needs. The pipeline compares the two before the step starts, and a step that can't run fails as `unsupported`, by name. The core holds no `if android`. When a platform gains an ability, its steps start working with no change anywhere else.

**Reached through `dyn`.** Which drivers and devices exist is only known when a flow is read, and a run holds several kinds at once, so the core holds them as `Arc<dyn Driver>` and `Arc<dyn Device>`. The core is not generic over them: generics here would buy nothing a person could measure and would cost build time and readable errors.

**One suite for every implementation.** `rehearse-ports` carries a set of tests written against the contract alone: given this tree, `act` does that; `settle` returns within its budget; a node that has gone answers `stale`. Every `Driver` runs it: the fake, the Flutter driver against the example app, UIAutomator against an emulator. A new driver is done when the suite passes.

## Steps: One List

Every step verb is declared once, in `rehearse-flow/src/step.rs`. The list as built:

```rust
steps! {
    "tap" => Tap, "doubleTap" => DoubleTap, "longPress" => LongPress, "swipe" => Swipe, "scroll" => Scroll,
    "setText" => SetText, "type" => Type, "erase" => Erase, "key" => Key,
    "see" => See, "notSee" => NotSee, "read" => Read, "screenshot" => Screenshot, "wait" => Wait,
    "network" => Network, "run" => Run, "repeat" => Repeat, "retry" => Retry,
}
```

`check`, `eval` and `script` join with the script engine; `http` with accounts; `system` came with Android, as a step that holds `pin` or one other step, run on the app the core calls `system`, whose driver is the device's outside one; `launch`, `stop`, `kill`, `clearState`, `openLink`, `back` and `permissions` follow; `flow` with sub-flows.

Each name is a struct holding the verb's arguments, in a file per family (`rehearse-flow/src/steps/gesture.rs`, `input.rs`, `look.rs`, `other.rs`), with how it is read from YAML and written back:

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

From that one list the macro and `xtask` make everything that must agree with it (the first is built; the rest come with `xtask schema` and the clients):

- the `Step` type the rest of the code matches on. A verb with no file in `rehearse-core/src/steps/` does not compile, because the match that carries steps out would have a gap;
- the flow's JSON Schema, with each field's comment as its description;
- the CLI's short forms (`rehearse tap …`) and what `rehearse help --json` lists;
- the guide the MCP `schema` tool gives an agent;
- the table of steps in DESIGN.md.

That is the pattern (a step is a command object; the list is the registry), and it is why "flow steps, MCP and the CLI are one vocabulary" is a property of the build and not a promise.

The list is closed on purpose: it is a Rust `enum`, checked by the compiler, not a table that plugins add to at run time. People extend flows with `flow:` (their own steps made of steps), `script:` and `run:`, which need no plugin system.

## The Driver in the App

`packages/rehearse_driver` mirrors the same ideas at a smaller size. It depends on Flutter's widgets layer and nothing else, Material included:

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
- **Platform differences**, when the web arrives, by conditional import (`dart.library.io`, `dart.library.js_interop`) in `launch.dart`, `network.dart` and `connection.dart` only. Today it is `dart:io`: desktops, Android, iOS.
- **Dart, but for one thing.** The Android part is the only native code: about sixty lines that read the launching intent's extras. Everything else is the same Dart on every platform.
- **Thin.** No selector matching, no waiting for a selector, no flow knowledge. It is as small as it can be because it is the one part that ships inside other people's apps, and because each further in-app driver must repeat it.
- **Both ends tested against the same examples.** Each file in `crates/rehearse-protocol/vectors/` is a message as JSON with what it means. Rust and Dart both read every file: what one writes, the other must read as the same thing.
- **Tested twice.** `flutter test` for the parts; then `cargo xtask driver` builds `example/` for this desktop with the driver in it and runs Rehearse's flows against it, through `crates/rehearse-cli/tests/flutter.rs`, so the two halves are tested together as people use them.

**The protocol is the plug-in line.** An inside driver for another framework is a package, in any language, that dials the socket and speaks `rehearse/1`. It needs no change to Rehearse and no Rust. That is the only extension point for third parties, and it is deliberate: a wire protocol can be versioned and tested from outside, where loaded libraries or scripts inside the runner could not.

## Contracts That Outlive a Release

Four things are read by code Rehearse does not ship with, so each carries a version and rules for changing:

| Contract | Version | Rule |
| --- | --- | --- |
| The protocol | `rehearse/1` | New methods, actions and fields may be added; a driver says what it has through abilities; a reader ignores what it doesn't know. Anything else is `rehearse/2`, and the runner speaks both for a time |
| Flows and the workspace | The schema | New keys may be added. A key that isn't known is an error, not ignored, so a misspelling is caught. A key is never given a new meaning |
| Results | `rehearse-results/1` | Fields may be added; readers ignore what they don't know |
| The host's API | With the binary | The CLI and the host are one binary, so they can't differ |

Strict where people write (flows), lenient where programs read (results, the protocol).

## Patterns: Used, and Left Out

| Pattern | Where | Why |
| --- | --- | --- |
| Ports and adapters | The whole | Growth is new adapters around a fixed core |
| Composition root | `rehearse-cli` | One place knows which adapters exist; no global state, no registry found at run time |
| Command, with a registry | Steps | One list feeds the parser, the schema, the CLI, MCP and the docs |
| Pipeline | Around each step | What is common is written once; verbs stay a few lines |
| Strategy | `Driver`, `Device`, `ScriptEngine`, `Judge` | The same step on any platform |
| Capability negotiation | Abilities | No platform checks in the core; partial drivers are welcome |
| Event stream, with subscribers | Results, live views, the recorder | Outputs are added without touching the engine, and can't disagree |
| Facade | `api.rs` | Clients can't reach past it, so they can't drift |
| Undo stack | The run | Every way of ending cleans up the same way. Today the end stops the apps, then what setup started, in reverse, then closes the ports it opened and has the device put back what it changed (its lock, airplane mode) |
| Tasks that own their state | Connections, processes | No locks to get wrong |

Left out, on purpose:

- **Plugins loaded at run time** (shared libraries, WebAssembly). The protocol already lets anyone add a driver, and flows already compose. A plugin API would be a fifth contract to keep stable, for no need anyone has yet.
- **A dependency-injection framework.** The binary builds the core by calling constructors. It is thirty lines.
- **A core generic over its adapters.** See Reached through `dyn`.
- **A contract for everything.** A port exists where there are, or will be, several implementations. HTTP requests, YAML and the file system have one each; the core uses a library directly and tests against a local server or a temporary folder.
- **Shared mutable state.** No singletons, no statics that change. What a function needs, it is given.

## Practices

**Errors.**
- Each library crate has its own error type, with a variant per thing that can go wrong; the binary alone uses a catch-all. A library never panics on input: no `unwrap` on anything that came from a file, a socket or a device (a lint enforces it).
- Every error a person can cause carries the code DESIGN.md lists and says what to do next. Errors in a flow point at the line.
- An adapter turns its own failures into the contract's errors at its edge. `adb`'s wording never reaches the core.

**Tests, from most to fewest.**
1. *The core against fakes.* `rehearse-ports` has a fake driver (a tree a test writes by hand, that changes on cue) and a fake device. Every step, every pipeline stage, every way a run can end is tested this way, in milliseconds, on any machine, with no app. This is where most tests live, and it is possible only because the core knows no adapter.
2. *Each adapter against its contract*, by the shared suite.
3. *Made files*, by snapshot: schemas, a run's `run.json` and `events.jsonl` for a fixed flow, error messages.
4. *The examples' flows*, on each OS and an emulator in CI: few, slow, and the proof that the pieces meet.

**One slice first.** Before any breadth: one step (`tap`), one flow, the fake driver, events to `events.jsonl`; then the same through the real Flutter driver on a desktop. Every contract gets exercised end to end while it is still cheap to change, and each later addition is a widening of something that already runs.

**Code.**
- `unsafe` is forbidden except in platform crates, where each use says why.
- Public items are few: a crate's `lib.rs` re-exports what it offers, and the rest is private. What is not public can be changed freely.
- Formatting and lints are the workspace's, and warnings fail CI.
- Dependencies are added with care: each is code to audit and a licence to check. Their versions are named once, in the root `Cargo.toml`; `Cargo.lock` is committed.
- Test code may `unwrap` and `panic`; each test file and test module says so with an `allow` at its top, and nothing else does.

**Security**, where DESIGN.md's rules live in the code, each in one place:
- *What a session may do* is a stage of the step pipeline, before the verb: it asks the session's policy whether this step may start a program or call this host. `rehearse-mcp` opens sessions with the strict policy; `rehearse test` with the open one. No verb checks for itself.
- *The app's words have their own type* (planned, with sessions). Text that came from a driver (labels, values, logs) is `AppText`, not `String`. It can be compared and shown, but turning it into a command's argument, a file's name or HTML takes a named function, so the places where it crosses a line can be listed by searching for them. Today: commands are lists with no shell (`rehearse-process`), and every page and XML file escapes all text.
- *Paths a flow names* stay inside the results folder: a screenshot's name is checked when the flow is read, and `ArtifactSink` refuses any path with `..`, a root or a drive. Folders to delete pass `refuse_to_clear` in `rehearse-platform-desktop` first.
- *Secrets* are masked in one place: the bus, before any subscriber sees an event. A sink cannot forget to.
- *The host's socket* is made by one function per OS in `rehearse-host`, with the permissions set as it is created, never after (planned, with sessions).
- `cargo xtask check` will run the checks for known faults and licences in dependencies (`cargo-deny`); not yet.

**Changes.**
- A change touches one crate where it can. A change to a contract (a port, the protocol, a schema) is its own pull request, with the reason in `docs/decisions/`.
- Commits name what they touch, as CONTRIBUTING.md shows: `fix(core): …`, `feat(platform-android): …`.
- `cargo xtask check` is what CI runs, so passing it at a desk means passing in CI. `cargo xtask driver` is the Dart side: it needs Flutter, and runs the driver's tests and the example app's flows.

## How to Add…

**A step.**
1. `rehearse-flow/src/steps/<family>.rs`: its arguments, how they are read and written back. Add its name to `steps!` in `step.rs`, and to `needs_app` if it doesn't touch an app.
2. `rehearse-core/src/steps/<family>.rs`: how it is carried out, and an arm in `steps/mod.rs`. The build fails until this exists.
3. Tests: reading it in `rehearse-flow/tests/flows.rs` (and its errors), running it in `rehearse-core/tests/engine.rs` against the fake driver.
4. Later, `cargo xtask schema docs`. Nothing else: the CLI and MCP have it already.

**An action a driver must perform** (a step needs something no existing action does).
1. `rehearse-protocol`: the action, and a vector for it.
2. `packages/rehearse_driver/lib/src/protocol.dart`: the action as a class of the sealed `Action`; the build then fails until `Surface.act` in `surface.dart` carries it out, with a test in `test/surface_test.dart`.
3. The same in each outside driver that can do it. Those that can't don't claim it, and the step is `unsupported` there.
4. A case in the shared suite.

**A platform.**
1. `crates/rehearse-platform-<name>/`: implement `Device`; pass the suite.
2. An outside driver, if the platform has a tree to read: implement `Driver` in the same crate.
3. One line in `rehearse-cli` to hand it to the core.

**A driver inside another framework.** A package that dials the socket and speaks the protocol, tested with the vectors. No change in this repo beyond listing it.

**A client.** A crate that depends on `rehearse-core` and calls `api.rs`, or a program that talks to `rehearse-host`.

**A report.** A `Sink` in `rehearse-results`, and a line where sinks are chosen.

**Something for scripts.** A module in `rehearse-script`, added to what the engine is given.

**A selector key.** The field in `rehearse-flow`'s `Selector` (and in `Selector::KEYS`), and its rule in `rehearse-core/src/select.rs`. No driver changes, because drivers don't match.
