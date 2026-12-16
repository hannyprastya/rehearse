// The test build's entry: `flutter build windows -t lib/main_rehearse.dart`.
// Release builds start from main.dart and never carry the driver.

import 'package:rehearse_driver/rehearse_driver.dart';

import 'main.dart' as app;

void main(List<String> args) => RehearseDriver.run(app.main, args: args);
