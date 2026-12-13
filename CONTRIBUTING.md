# Contributing

Thanks for helping. Issues and pull requests are welcome.

Before you open a pull request, run `cargo xtask check`: formatting, the dependency rule between crates, lints with warnings as errors, and every test. It is what CI runs. If you changed the Dart driver or the protocol, run `cargo xtask driver` too, with Flutter's `bin` folder on the PATH: it runs the driver's tests and drives a real app built with it. How the code is laid out, and how to add a step, a platform or a driver, is in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Licence of contributions

By contributing, you agree that your contribution is licensed under the licence of the files it changes: AGPL-3.0 outside `packages/`, MPL-2.0 for `packages/rehearse_driver`. Only send work you wrote or have the right to submit. You keep the copyright to it.
