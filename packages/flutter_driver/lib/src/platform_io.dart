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

/// Whether [host] is the Mac at the other end of this iPhone's cable: on iOS, an address of the
/// cable's own network (a tunnel's, `utun…`), which only this iPhone and that Mac are on, and not
/// this iPhone's own address there. Nowhere else, and on no other network.
Future<bool> cablePeer(String host) async {
  if (!Platform.isIOS) return false;
  final peer = InternetAddress.tryParse(host.replaceAll('[', '').replaceAll(']', ''));
  if (peer == null || peer.type != InternetAddressType.IPv6) return false;
  final interfaces = await NetworkInterface.list(type: InternetAddressType.IPv6, includeLinkLocal: false);
  for (final i in interfaces.where((i) => i.name.startsWith('utun'))) {
    for (final own in i.addresses) {
      if (own.rawAddress.length == 16 && sameNetwork64(own.rawAddress, peer.rawAddress) && own != peer) return true;
    }
  }
  return false;
}

/// Whether two IPv6 addresses are on the same /64.
bool sameNetwork64(List<int> a, List<int> b) {
  for (var i = 0; i < 8; i++) {
    if (a[i] != b[i]) return false;
  }
  return true;
}
