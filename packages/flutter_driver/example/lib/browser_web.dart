import 'dart:js_interop';

import 'package:web/web.dart' as web;

/// The files a person chooses, each with its text, from a field made for this click and never added to
/// the page, as some code has it: nothing that looks for elements on the page finds it.
Future<List<(String name, String text)>> chooseFromLooseField() async {
  final field = web.HTMLInputElement()
    ..type = 'file'
    ..multiple = true;
  final chosen = field.onChange.first;
  field.click();
  await chosen;
  final files = field.files!;
  return [for (var i = 0; i < files.length; i++) (files.item(i)!.name, (await files.item(i)!.text().toDart).toDart)];
}

/// Whether the browser opened one: it does only just after a person did something on the page.
bool openTab() => web.window.open('about:blank', '_blank') != null;
