# Changelog

## Unreleased

- A tap, a double tap, a long press, `setText` and a swipe from an element no longer land on what
  covers it, such as a bar that floats over the end of a list. The element is moved to the middle
  of its list, or touched where it shows; if it is covered whole, the step waits up to 5 seconds
  for the cover to go, then fails and names it.
- An element its list has scrolled half away is touched on the half that shows.
- A row that can itself be swiped aside (`Dismissible`) is scrolled into view, as other rows are.

## 1.0.0

- First release on pub.dev, with Rehearse 1.0.0: the driver a Flutter app's test build carries, so
  `rehearse` can drive it through flows written in YAML on Windows, macOS, Linux, Android, iOS and
  the web.
