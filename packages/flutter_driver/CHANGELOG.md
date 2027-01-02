# Changelog

## 1.2.1

- Released together with Rehearse 1.2.1. Nothing else changes in the driver: an app built with 1.2.0
  works as before.

## 1.2.0

- The driver takes finer pictures than the screen's own when Rehearse asks for them, as it does for
  the video guides of 1.2.0, so an app's text stays sharp when the video comes close.
- Released together with Rehearse 1.2.0. An app built with 1.1.0 works with it too; its pictures are
  as fine as its screen.

## 1.1.0

- Released together with Rehearse 1.1.0, where `openLink` can start the app on Android and on an iOS
  simulator. Nothing else changes in the driver: an app built with 1.0.1 works as before.

## 1.0.1

- A tap, a double tap, a long press, `setText` and a swipe from an element no longer land on what
  covers it, such as a bar that floats over the end of a list. The element is moved to the middle
  of its list, or touched where it shows; if it is covered whole, the step waits up to 5 seconds
  for the cover to go, then fails and names it.
- A row that can itself be swiped aside (`Dismissible`) is scrolled into view, as other rows are.
- `type`, `erase`, `paste` and `key: enter` go to the field that had the focus while another app's
  window is in front, where Flutter sets the focus aside (desktops and the web).

## 1.0.0

- First release on pub.dev, with Rehearse 1.0.0: the driver a Flutter app's test build carries, so
  `rehearse` can drive it through flows written in YAML on Windows, macOS, Linux, Android, iOS and
  the web.
