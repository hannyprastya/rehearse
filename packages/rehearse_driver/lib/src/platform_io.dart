import 'dart:io';

import 'awake_macos.dart';
import 'environment_ios.dart';
import 'launch.dart';

/// The run's settings, as the runner hands them to an app on a desktop or an
/// iOS simulator: environment variables. Dart's own map of them is always
/// empty on iOS, so there each is asked of the system by name.
Map<String, String> launchValues() => Platform.isIOS
    ? {
        for (final name in [...LaunchNames.all, LaunchNames.args]) name: ?iosVariable(name),
      }
    : Platform.environment;

/// Whether the settings may instead be in Android's launching intent.
bool get runsOnAndroid => Platform.isAndroid;

/// The platform's name, as `hello` says it.
String get platformName => Platform.operatingSystem;

/// Keeps the app at full speed while it is driven, wherever its window is.
void stayAwake() {
  if (Platform.isMacOS) stayAwakeOnMacOS();
}
