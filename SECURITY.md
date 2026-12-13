# Security

## Reporting a fault

Report a security fault in private, never in a public issue: open the repo's **Security** tab and choose **Report a vulnerability**, which only the maintainers can read. Say what an attacker could do, and how: the version (`rehearse --version`, and the `rehearse_driver` version in your `pubspec.lock`), the OS, and the smallest flow, workspace or app that shows it.

You will hear back within a week. Once a fix is released, the advisory is published, and you are named in it unless you would rather not be.

## What counts

Rehearse runs on a developer's machine or a CI runner, drives apps built for testing, and can be driven by an AI agent. A fault is anything that lets one of these do more than [docs/DESIGN.md](docs/DESIGN.md#security) says it may:

- **The test build's driver** listens to no one: it dials only the run's address on its own machine, and only with the run's token. A driver that answers another caller, or that a release build carries without `rehearse check --release` noticing, is a fault.
- **The run's sockets and session pipes** are for the user who started them. A way for another user or another machine to reach them is a fault.
- **An agent over MCP** starts no programs and reaches only the hosts the workspace and the flow name, unless the server was started with `--allow-commands`. A way past either, including one through what an app shows, is a fault.
- **Secrets** a workspace names are masked in every result and log. One that shows is a fault.
- **Devices** are put back as they were: a screen lock, a setting or a user that a run leaves behind is a fault.

Not faults: what a flow does with the permissions it is given (a `run:` step runs what it names, which is its purpose), and faults in an app under test.

## Supported versions

Until 1.0, only the latest release is supported, and fixes come in a new release.
