import 'package:flutter/widgets.dart';

/// Only the web shows a page this way: elsewhere the app uses a web view.
Widget pageView(String html, void Function(String message) said) =>
    throw UnsupportedError('a page as an element of the page is for the web');
