# Contributing

Thanks for helping. Issues and pull requests are welcome.

Before you open a pull request, run `cargo xtask check`: formatting, the dependency rule between crates, lints with warnings as errors, and every test. It is what CI runs. If you changed the Dart driver or the protocol, run `cargo xtask driver` too, with Flutter's `bin` folder on the PATH: it runs the driver's tests and drives a real app built with it. How the code is laid out, and how to add a step, a platform or a driver, is in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Sign your commits off

Rehearse takes contributions under the Developer Certificate of Origin (below): by signing a commit off, you certify that you wrote it, or otherwise have the right to submit it, under the licence of the files it changes (AGPL-3.0 outside `packages/`, MPL-2.0 for `packages/rehearse_driver`). Add a `Signed-off-by` line with your name and email to each commit:

```sh
git commit -s -m "fix(runner): a step's timeout counts from when the screen settles"
```

A pull request whose commits aren't all signed off can't be merged. You keep the copyright to your contribution; it is licensed to everyone under the project's licences, as the rest of the code is.

## Developer Certificate of Origin

```
Developer Certificate of Origin
Version 1.1

Copyright (C) 2004, 2006 The Linux Foundation and its contributors.

Everyone is permitted to copy and distribute verbatim copies of this
license document, but changing it is not allowed.


Developer's Certificate of Origin 1.1

By making a contribution to this project, I certify that:

(a) The contribution was created in whole or in part by me and I
    have the right to submit it under the open source license
    indicated in the file; or

(b) The contribution is based upon previous work that, to the best
    of my knowledge, is covered under an appropriate open source
    license and I have the right under that license to submit that
    work with modifications, whether created in whole or in part
    by me, under the same open source license (unless I am
    permitted to submit under a different license), as indicated
    in the file; or

(c) The contribution was provided directly to me by some other
    person who certified (a), (b) or (c) and I have not modified
    it.

(d) I understand and agree that this project and the contribution
    are public and that a record of the contribution (including all
    personal information I submit with it, including my sign-off) is
    maintained indefinitely and may be redistributed consistent with
    this project or the open source license(s) involved.
```
