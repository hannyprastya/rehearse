/// Lets Rehearse drive a Flutter app through flows written in YAML.
///
/// Import it only from the test build's entry point (`lib/main_rehearse.dart`),
/// so release builds never carry it.
library;

export 'src/driver.dart' show RehearseDriver, TextsCallback;
