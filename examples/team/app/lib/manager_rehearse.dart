// The manager app's test build: `flutter build apk -t lib/manager_rehearse.dart`.
// Release builds start from manager.dart and never carry the driver.

import 'package:rehearse_driver/rehearse_driver.dart';

import 'manager.dart' as app;

void main(List<String> args) => RehearseDriver.run(app.main, args: args);
