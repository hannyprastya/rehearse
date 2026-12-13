# Rehearse

Run your app through flows written in YAML, and check what it shows. Its driver lives inside a Flutter app's test build, so one flow runs on a desktop and on Android; on Android it also answers the system's own screens, such as a permission dialog or the PIN prompt. Flows are written to be read and written by agents as well as people.

[docs/DESIGN.md](docs/DESIGN.md) says what it does, and [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) how its code is shaped. What is planned, each feature with its own issue, is in [the roadmap](https://github.com/beemata/rehearse/issues/1).

## What It Does

A run of a real Flutter app, end to end, tested on Windows and on an Android emulator: `rehearse test` reads a workspace and its flows, runs their setup commands, starts the app's test build (on this machine, or on an Android device through `adb`) with the run's address and token, waits for the Dart driver inside it to dial in over a WebSocket, takes the steps, and writes `run.json`, `events.jsonl`, `junit.xml`, `report.html`, screenshots and a bundle for each failure. `rehearse check` validates flows. [`packages/rehearse_driver`](packages/rehearse_driver) says how to put the driver in an app.

- Steps: `tap`, `doubleTap`, `longPress`, `swipe`, `scroll` (and `scroll: { until: … }`), `setText`, `type`, `erase`, `key`, `see`, `notSee`, `read`, `screenshot`, `wait`, `network`, `run`, `repeat`, `retry`, `system`, with `on`, `when`, `timeout`, `settle`, `label` and `optional` beside any of them.
- Selectors: by id, translation key (`t`, from the app's ARB or JSON translation files), text, role, value, state, place and size.
- Variables: `vars`, `--var`, `${env.NAME}` for names the workspace allows, captures from `read` and `run`; secrets masked in every result.
- Android: the app installed, cleared and given its permissions (`allow`, `deny`, `ask`); `system:` steps on the system's own screens; the device's PIN set, typed and taken off; the whole device taken offline.
- Crashes, hangs, apps that never connect and drivers of another version are each reported as such.
- Sessions: an app kept running to explore one step at a time (`rehearse session start`, `rehearse tree`, `rehearse do`, `rehearse tap e12`), and the steps that worked written back as a flow (`rehearse steps`).
- Agents: `rehearse mcp` serves the same over MCP, and [`skills/rehearse/SKILL.md`](skills/rehearse/SKILL.md) teaches an agent the loop.

It has been run on Windows and on an Android emulator; macOS and Linux are built for, and not yet run.

## With Claude Code

Build `rehearse` (below) and put it on the PATH, then, from your app's folder (where `rehearse.yaml` and `flows/` are):

```sh
claude mcp add rehearse -- rehearse mcp
```

Claude Code can then start your app, read its screen, take steps, and save what worked as a flow. For agents that work through a shell instead, copy [`skills/rehearse`](skills/rehearse) into your project's `.claude/skills/`. Over MCP, an agent's steps can't start programs (`run`, a `setup:` it writes itself) unless the server is started with `rehearse mcp --allow-commands`; flows saved as files start what they name.

## Building

With Rust (stable) installed:

```sh
cargo xtask check      # formatting, the dependency rule, lints, build, every test: what a change must pass
cargo xtask driver     # the Dart driver's tests, then a real Flutter app driven end to end (needs Flutter;
                       #   also runs on Android when a device or emulator is attached)
cargo run -p rehearse-cli -- test path/to/flows
```

## Licence

Changes to Rehearse stay open:

- **The runner and the CLI** (everything outside `packages/`) are under the [GNU Affero General Public License v3.0](LICENSE) (`AGPL-3.0-only`). A changed version, whether distributed or offered to others over a network, such as a hosted test service, must make its source available under the same licence.
- **The Dart driver** (`packages/rehearse_driver`), which is compiled into the apps it tests, is under the [Mozilla Public License 2.0](packages/rehearse_driver/LICENSE) (`MPL-2.0`). Changes to its own files must be published; the app it is compiled into stays its owner's, under any licence.
- **Your flows** (the YAML files you write) and your apps are yours: running Rehearse on them places no licence on them.

Contributions are accepted under the Developer Certificate of Origin: see [CONTRIBUTING.md](CONTRIBUTING.md).
