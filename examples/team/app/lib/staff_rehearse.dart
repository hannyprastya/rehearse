// The staff app's test build: `flutter build apk -t lib/staff_rehearse.dart`.
// Release builds start from staff.dart and never carry the driver.

import 'package:rehearse_driver/rehearse_driver.dart';

import 'staff.dart' as app;

void main(List<String> args) => RehearseDriver.run(app.main, args: args);
