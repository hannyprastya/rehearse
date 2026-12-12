# Rehearse

Run your app through flows written in YAML, and check what it shows and what its backend recorded. The first driver lives inside a Flutter app's test build, so one flow runs on Windows, macOS, Linux and Android (iOS and the web next). Agents such as Claude Code drive it through an MCP server: they explore the running app, write the flow, and the flow replays without them.

Status: being built, before v0.1. See [docs/DESIGN.md](docs/DESIGN.md) for what it does, and [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for how its code is shaped.

## What Works Today

A run of a real Flutter app, end to end, tested on Windows and on an Android emulator: `rehearse test` reads a workspace and its flows, runs their setup commands, starts the app's test build (on this machine, or on an Android device through `adb`) with the run's address and token, waits for the Dart driver inside it to dial in over a WebSocket, takes the steps, and writes `run.json`, `events.jsonl`, `junit.xml`, `report.html`, screenshots and a bundle for each failure. `rehearse check` validates flows. [`packages/rehearse_driver`](packages/rehearse_driver) says how to put the driver in an app.

- Steps: `tap`, `doubleTap`, `longPress`, `swipe`, `scroll` (and `scroll: { until: … }`), `setText`, `type`, `erase`, `key`, `see`, `notSee`, `read`, `screenshot`, `wait`, `network`, `run`, `repeat`, `retry`, with `on`, `when`, `timeout`, `settle`, `label` and `optional` beside any of them.
- Selectors: every key in DESIGN.md, `t` included (from the app's ARB or JSON translation files).
- Variables: `vars`, `--var`, `${env.NAME}` for names the workspace allows, captures from `read` and `run`; secrets masked in every result.
- Crashes, hangs, apps that never connect and drivers of another version are each reported as such.

Not yet: Android's `system:` steps and device PIN, sessions, MCP, scripting beyond plain variables, `http`, and the rest DESIGN.md lists under v0.1. Only Windows and an Android emulator have been run so far; macOS and Linux paths are written but untested.

## Building

With Rust (stable) installed:

```sh
cargo xtask check      # formatting, the dependency rule, lints, build, every test: what CI will run
cargo xtask driver     # the Dart driver's tests, then a real Flutter app driven end to end (needs Flutter;
                       #   also runs on Android when a device or emulator is attached)
cargo run -p rehearse-cli -- test path/to/flows
```

## Licence

Changes to Rehearse stay open:

- **The runner, the CLI and the MCP server** (everything outside `packages/`) are under the [GNU Affero General Public License v3.0](LICENSE) (`AGPL-3.0-only`). A changed version, whether distributed or offered to others over a network, such as a hosted test service, must make its source available under the same licence.
- **The Dart driver** (`packages/rehearse_driver`), which is compiled into the apps it tests, is under the [Mozilla Public License 2.0](packages/rehearse_driver/LICENSE) (`MPL-2.0`). Changes to its own files must be published; the app it is compiled into stays its owner's, under any licence.
- **Your flows** (the YAML files you write) and your apps are yours: running Rehearse on them places no licence on them.

Contributions are accepted under the Developer Certificate of Origin: see [CONTRIBUTING.md](CONTRIBUTING.md).
