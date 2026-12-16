import 'dart:js_interop';
import 'dart:js_interop_unsafe';
import 'dart:ui_web' as ui_web;

import 'package:flutter/widgets.dart';
import 'package:web/web.dart' as web;

const _type = 'example-page';
bool _registered = false;
void Function(String message)? _said;

/// [html] shown in a `div` of the page, as a platform view: Flutter draws
/// around it and can't see inside, as with a web view on a phone. The page
/// calls `Example.postMessage(…)`, as a web view's JavaScript channel, and
/// [said] hears it.
Widget pageView(String html, void Function(String message) said) {
  _said = said;
  if (!_registered) {
    _registered = true;
    final channel = JSObject();
    channel['postMessage'] = ((JSString message) => _said?.call(message.toDart)).toJS;
    globalContext['Example'] = channel;
    ui_web.platformViewRegistry.registerViewFactory(_type, (int id) {
      final div = web.document.createElement('div') as web.HTMLDivElement;
      div.style
        ..width = '100%'
        ..height = '100%'
        ..background = 'white'
        ..overflow = 'auto';
      div.innerHTML = html.toJS;
      return div;
    });
  }
  return const HtmlElementView(viewType: _type);
}
