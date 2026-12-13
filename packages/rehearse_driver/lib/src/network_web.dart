import 'dart:js_interop';
import 'dart:js_interop_unsafe';

import 'package:flutter/foundation.dart';
import 'package:web/web.dart' as web;

/// Takes a web app offline, as if unplugged, for `network: offline`.
///
/// The browser's two ways to ask for something, `fetch` and
/// `XMLHttpRequest` (which `package:http`, `dio` and Firebase's web SDK use),
/// are wrapped once, as the driver starts: while offline, a request fails as
/// a lost network makes it fail (a `TypeError` from `fetch`, an `error`
/// event on the request). WebSockets are not touched, the driver's own among
/// them; nor are service workers, or requests the app made before going offline.
final class NetworkSwitch {
  final ValueNotifier<bool> _online = ValueNotifier(true);

  /// Whether the app is online. Listen to hear when it changes.
  ValueListenable<bool> get online => _online;

  bool get isOnline => _online.value;

  void set(bool online) {
    if (online == _online.value) return;
    _online.value = online;
    web.window.setProperty(_flag.toJS, (!online).toJS);
  }

  /// Runs [body] with the gate in place.
  R runGated<R>(R Function() body) {
    _install();
    return body();
  }

  static const _flag = '__rehearseOffline';

  static bool _installed = false;

  static void _install() {
    if (_installed) return;
    _installed = true;
    final script = web.document.createElement('script') as web.HTMLScriptElement;
    script.text =
        '''
(function () {
  var flag = '$_flag';
  var fetch0 = window.fetch;
  if (fetch0) {
    window.fetch = function () {
      if (window[flag]) return Promise.reject(new TypeError('Failed to fetch: Rehearse has taken this app offline'));
      return fetch0.apply(this, arguments);
    };
  }
  var send0 = XMLHttpRequest.prototype.send;
  XMLHttpRequest.prototype.send = function () {
    if (window[flag]) {
      var xhr = this;
      setTimeout(function () { xhr.dispatchEvent(new ProgressEvent('error')); xhr.dispatchEvent(new ProgressEvent('loadend')); }, 0);
      return;
    }
    return send0.apply(this, arguments);
  };
})();
''';
    web.document.head?.append(script);
  }
}
