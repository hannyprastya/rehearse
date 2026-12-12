# The Driver's Example App

What Rehearse's own flows drive to test `rehearse_driver` on a real Flutter app: a sign-in screen (a PIN, a button, a checkbox), then a home screen (a list longer than the window, a sync button that calls a small backend the app starts on this machine, a shortcut, and a button that throws).

```sh
flutter build windows -t lib/main_rehearse.dart     # or linux, macos
rehearse test                                       # runs flows/ against the build
```

`cargo xtask driver`, from the repo's root, does both, and checks what the results hold.
