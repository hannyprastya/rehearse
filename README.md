# Rehearse

Run your app through flows written in YAML, and check what it shows and what its backend recorded. The first driver lives inside a Flutter app's test build, so one flow runs on Windows, macOS, Linux and Android (iOS and the web next). Agents such as Claude Code drive it through an MCP server: they explore the running app, write the flow, and the flow replays without them.

Status: design, before v0.1. See [docs/DESIGN.md](docs/DESIGN.md).

Licence: Apache-2.0.
