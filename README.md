# Rehearse

Run your app through flows written in YAML, and check what it shows and what its backend recorded. The first driver lives inside a Flutter app's test build, so one flow runs on Windows, macOS, Linux and Android (iOS and the web next). Agents such as Claude Code drive it through an MCP server: they explore the running app, write the flow, and the flow replays without them.

Status: design, before v0.1. See [docs/DESIGN.md](docs/DESIGN.md).

## Licence

Changes to Rehearse stay open:

- **The runner, the CLI and the MCP server** (everything outside `packages/`) are under the [GNU Affero General Public License v3.0](LICENSE) (`AGPL-3.0-only`). A changed version, whether distributed or offered to others over a network, such as a hosted test service, must make its source available under the same licence.
- **The Dart driver** (`packages/rehearse_driver`), which is compiled into the apps it tests, is under the [Mozilla Public License 2.0](packages/rehearse_driver/LICENSE) (`MPL-2.0`). Changes to its own files must be published; the app it is compiled into stays its owner's, under any licence.
- **Your flows** (the YAML files you write) and your apps are yours: running Rehearse on them places no licence on them.

Contributions are accepted under the Developer Certificate of Origin: see [CONTRIBUTING.md](CONTRIBUTING.md).
