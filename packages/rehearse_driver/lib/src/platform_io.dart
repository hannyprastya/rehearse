import 'dart:io';

/// The run's settings, as the runner hands them to a desktop app: environment variables.
Map<String, String> launchValues() => Platform.environment;

/// Whether the settings may instead be in Android's launching intent.
bool get runsOnAndroid => Platform.isAndroid;

/// The platform's name, as `hello` says it.
String get platformName => Platform.operatingSystem;
