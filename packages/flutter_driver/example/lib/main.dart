// The example app: what Rehearse's own flows drive to test the driver.
//
// A sign-in screen (a PIN, a button, a checkbox), then a home screen (a
// greeting, a list longer than the window, a sync button that calls the
// app's backend, a shortcut). The backend is a small server the app starts
// on this machine, so going offline has something real to cut off. On
// Android, two buttons make the system show its own screens over the app:
// the camera permission's dialog, and the prompt for the device's PIN; on
// iOS, one asks for the microphone. On both, `rehearse-example://` links open
// the app, and home says which came last, and whether it started the app.

import 'package:file_selector_platform_interface/file_selector_platform_interface.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:http/http.dart' as http;
import 'package:material_ui/material_ui.dart';
import 'package:webview_flutter/webview_flutter.dart';

import 'backend.dart';
import 'browser.dart';
import 'page_view.dart';

/// The PIN that signs in.
const pin = '1234';

Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  runApp(ExampleApp(backend: await startBackend()));
}

class ExampleApp extends StatefulWidget {
  const ExampleApp({super.key, required this.backend});
  final Uri backend;

  @override
  State<ExampleApp> createState() => _ExampleAppState();
}

class _ExampleAppState extends State<ExampleApp> {
  bool signedIn = false;

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'Rehearse example',
      theme: ThemeData(colorSchemeSeed: Colors.teal),
      darkTheme: ThemeData(colorSchemeSeed: Colors.teal, brightness: Brightness.dark),
      home: signedIn
          ? HomeScreen(backend: widget.backend, onSignOut: () => setState(() => signedIn = false))
          : SignInScreen(onSignedIn: () => setState(() => signedIn = true)),
    );
  }
}

class SignInScreen extends StatefulWidget {
  const SignInScreen({super.key, required this.onSignedIn});
  final VoidCallback onSignedIn;

  @override
  State<SignInScreen> createState() => _SignInScreenState();
}

class _SignInScreenState extends State<SignInScreen> {
  final TextEditingController entered = TextEditingController();
  bool remember = false;
  bool wrong = false;

  @override
  void dispose() {
    entered.dispose();
    super.dispose();
  }

  void signIn() {
    if (entered.text == pin) {
      debugPrint('signed in');
      widget.onSignedIn();
    } else {
      debugPrint('wrong PIN: ${entered.text.length} digits');
      setState(() => wrong = true);
    }
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(title: const Text('Sign in'), actions: const [ThemeShown()]),
      body: Padding(
        padding: const EdgeInsets.all(24),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Semantics(
              identifier: 'pin',
              child: TextField(
                controller: entered,
                decoration: const InputDecoration(labelText: 'PIN', hintText: '4 digits'),
                keyboardType: TextInputType.number,
                inputFormatters: [FilteringTextInputFormatter.digitsOnly],
                onSubmitted: (_) => signIn(),
              ),
            ),
            const SizedBox(height: 16),
            Semantics(
              identifier: 'signIn',
              child: FilledButton(onPressed: signIn, child: const Text('Sign in')),
            ),
            CheckboxListTile(
              title: const Text('Remember me'),
              value: remember,
              onChanged: (v) => setState(() => remember = v ?? false),
            ),
            if (wrong) Semantics(identifier: 'error', child: const Text('Wrong PIN')),
          ],
        ),
      ),
    );
  }
}

class HomeScreen extends StatefulWidget {
  const HomeScreen({super.key, required this.backend, required this.onSignOut});
  final Uri backend;
  final VoidCallback onSignOut;

  @override
  State<HomeScreen> createState() => _HomeScreenState();
}

/// The app's own native side (Android and iOS): asks the system for things a
/// person answers on the system's own screens, and gives the links the app is opened with.
const device = MethodChannel('example/device');

class _HomeScreenState extends State<HomeScreen> {
  String status = 'Ready';
  String? syncState;
  String? deviceState;

  @override
  void initState() {
    super.initState();
    // A link the app is opened with while it runs, and the one it was started from.
    device.setMethodCallHandler((call) async {
      if (call.method == 'link') say('Opened ${call.arguments}');
    });
    startedFrom();
  }

  Future<void> startedFrom() async {
    final phone = defaultTargetPlatform == TargetPlatform.android || defaultTargetPlatform == TargetPlatform.iOS;
    if (kIsWeb || !phone) return;
    final link = await device.invokeMethod<String>('firstLink');
    if (link != null && mounted) say('Started from $link');
  }

  @override
  void dispose() {
    device.setMethodCallHandler(null);
    super.dispose();
  }

  Future<void> ask(String what, String label) async {
    final answer = await device.invokeMethod<String>(what);
    debugPrint('$label: $answer');
    setState(() => deviceState = '$label: $answer');
  }

  String? picked;

  Future<void> chooseFile() async {
    // Only Windows and the web show the button: their plugins alone are dependencies, so other platforms build
    // without one.
    final file = await FileSelectorPlatform.instance.openFile(initialDirectory: startFolder());
    debugPrint('picked: ${file?.name}');
    // On the web its text too: a name alone would not say that the browser let the app read it.
    final text = kIsWeb && file != null ? ': ${(await file.readAsString()).trim()}' : '';
    setState(() => picked = file == null ? 'Nothing chosen' : 'Chose ${file.name}$text');
  }

  Future<void> chooseLoose() async {
    final files = await chooseFromLooseField();
    setState(() => picked = 'Chose ${files.map((f) => '${f.$1}: ${f.$2.trim()}').join(', ')}');
  }

  String? tab;

  void newTab() {
    final opened = openTab();
    setState(() => tab = opened ? 'New tab: opened' : 'New tab: blocked');
  }

  void say(String s) {
    debugPrint(s);
    setState(() => status = s);
  }

  Future<void> sync() async {
    try {
      await http.get(widget.backend).timeout(const Duration(seconds: 5));
      debugPrint('synced');
      setState(() => syncState = 'Synced');
    } catch (e) {
      debugPrint('sync failed: offline ($e)');
      setState(() => syncState = 'Offline');
    }
  }

  @override
  Widget build(BuildContext context) {
    return CallbackShortcuts(
      bindings: {const SingleActivator(LogicalKeyboardKey.keyS, control: true): () => say('Saved')},
      child: Focus(
        autofocus: true,
        child: Scaffold(
          appBar: AppBar(title: const Text('Home'), actions: const [ThemeShown()]),
          body: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Padding(
                padding: const EdgeInsets.all(16),
                child: GestureDetector(
                  onDoubleTap: () => say('Waved'),
                  child: Semantics(identifier: 'greeting', child: const Text('Signed in\nWelcome back')),
                ),
              ),
              Semantics(identifier: 'status', child: Text(status)),
              Padding(
                padding: const EdgeInsets.all(8),
                child: Wrap(
                  spacing: 8,
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: [
                    Semantics(
                      identifier: 'sync',
                      child: FilledButton(onPressed: sync, child: const Text('Sync')),
                    ),
                    if (syncState != null) Semantics(identifier: 'syncState', child: Text(syncState!)),
                    Semantics(
                      identifier: 'break',
                      child: TextButton(
                        onPressed: () => throw StateError('the Break button was pressed'),
                        child: const Text('Break'),
                      ),
                    ),
                    Semantics(
                      identifier: 'freeze',
                      child: TextButton(
                        // Busy for 40s just after the tap is answered: input
                        // that arrives meanwhile goes unanswered, and Android
                        // shows its "isn't responding" dialog.
                        onPressed: () => Future<void>.delayed(const Duration(milliseconds: 200), () {
                          final until = DateTime.now().add(const Duration(seconds: 40));
                          while (DateTime.now().isBefore(until)) {}
                          setState(() => status = 'thawed');
                        }),
                        child: const Text('Freeze'),
                      ),
                    ),
                    Semantics(
                      identifier: 'signOut',
                      child: OutlinedButton(onPressed: widget.onSignOut, child: const Text('Sign out')),
                    ),
                  ],
                ),
              ),
              // Windows: the system's own file dialog, which `system:` steps answer.
              if (!kIsWeb && defaultTargetPlatform == TargetPlatform.windows)
                Padding(
                  padding: const EdgeInsets.symmetric(horizontal: 8),
                  child: Wrap(
                    spacing: 8,
                    crossAxisAlignment: WrapCrossAlignment.center,
                    children: [
                      Semantics(
                        identifier: 'chooseFile',
                        child: OutlinedButton(onPressed: chooseFile, child: const Text('Choose a file')),
                      ),
                      if (picked != null) Semantics(identifier: 'picked', child: Text(picked!)),
                    ],
                  ),
                ),
              // Phones: the system's own prompts, which `system:` steps answer, and a web view.
              if (!kIsWeb &&
                  (defaultTargetPlatform == TargetPlatform.android || defaultTargetPlatform == TargetPlatform.iOS))
                Padding(
                  padding: const EdgeInsets.symmetric(horizontal: 8),
                  child: Wrap(
                    spacing: 8,
                    crossAxisAlignment: WrapCrossAlignment.center,
                    children: [
                      // A real iPhone's camera too; a simulator has none.
                      Semantics(
                        identifier: 'askCamera',
                        child: OutlinedButton(onPressed: () => ask('camera', 'camera'), child: const Text('Camera')),
                      ),
                      if (defaultTargetPlatform == TargetPlatform.android) ...[
                        Semantics(
                          identifier: 'approve',
                          child: OutlinedButton(
                            onPressed: () => ask('confirm', 'request'),
                            child: const Text('Approve'),
                          ),
                        ),
                      ],
                      // A simulator has no camera: its microphone asks as a camera would.
                      if (defaultTargetPlatform == TargetPlatform.iOS)
                        Semantics(
                          identifier: 'askMicrophone',
                          child: OutlinedButton(
                            onPressed: () => ask('microphone', 'microphone'),
                            child: const Text('Microphone'),
                          ),
                        ),
                      if (deviceState != null) Semantics(identifier: 'deviceState', child: Text(deviceState!)),
                      Semantics(
                        identifier: 'openWeb',
                        child: OutlinedButton(
                          onPressed: () =>
                              Navigator.of(context).push(MaterialPageRoute<void>(builder: (_) => const WebScreen())),
                          child: const Text('Web view'),
                        ),
                      ),
                    ],
                  ),
                ),
              // The web: a platform view, and the browser's file chooser, which `chooseFile` steps answer.
              if (kIsWeb)
                Padding(
                  padding: const EdgeInsets.symmetric(horizontal: 8),
                  child: Wrap(
                    spacing: 8,
                    crossAxisAlignment: WrapCrossAlignment.center,
                    children: [
                      Semantics(
                        identifier: 'openWeb',
                        child: OutlinedButton(
                          onPressed: () =>
                              Navigator.of(context).push(MaterialPageRoute<void>(builder: (_) => const WebScreen())),
                          child: const Text('Web view'),
                        ),
                      ),
                      Semantics(
                        identifier: 'chooseFile',
                        child: OutlinedButton(onPressed: chooseFile, child: const Text('Choose a file')),
                      ),
                      OutlinedButton(onPressed: chooseLoose, child: const Text('Choose files')),
                      // A menu's item: gone once it is tapped, before the chooser it opens is answered.
                      Semantics(
                        identifier: 'more',
                        child: PopupMenuButton<void>(
                          tooltip: 'More',
                          itemBuilder: (_) => [PopupMenuItem(onTap: chooseFile, child: const Text('Import'))],
                        ),
                      ),
                      Semantics(
                        identifier: 'newTab',
                        child: OutlinedButton(onPressed: newTab, child: const Text('New tab')),
                      ),
                      if (tab != null) Semantics(identifier: 'tab', child: Text(tab!)),
                      if (picked != null) Semantics(identifier: 'picked', child: Text(picked!)),
                    ],
                  ),
                ),
              Expanded(
                child: Semantics(
                  identifier: 'items',
                  child: ListView.builder(
                    itemCount: 30,
                    itemBuilder: (context, i) => ListTile(
                      title: Text('Item ${i + 1}'),
                      onTap: () => say('Opened Item ${i + 1}'),
                      onLongPress: () => say('Held Item ${i + 1}'),
                    ),
                  ),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

/// Whether the system asks for light or dark: what a flow's `darkMode` changed, as the app heard it.
class ThemeShown extends StatelessWidget {
  const ThemeShown({super.key});

  @override
  Widget build(BuildContext context) {
    final dark = MediaQuery.platformBrightnessOf(context) == Brightness.dark;
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 16),
      child: Center(
        child: Semantics(identifier: 'theme', child: Text(dark ? 'Dark' : 'Light')),
      ),
    );
  }
}

/// A web view (Android), or on the web the page as an element of the page (a
/// platform view): a page whose button the app's driver can't see, and the
/// device's outside driver can. Its click comes back to the app.
class WebScreen extends StatefulWidget {
  const WebScreen({super.key});

  @override
  State<WebScreen> createState() => _WebScreenState();
}

class _WebScreenState extends State<WebScreen> {
  static const page = '''
<!doctype html><html><head><meta name="viewport" content="width=device-width, initial-scale=1"></head>
<body style="font: 20px sans-serif; padding: 24px">
  <p>Inside the web view</p>
  <button id="inside" style="font-size: 20px; padding: 12px" onclick="Example.postMessage('clicked')">Press inside</button>
</body></html>''';

  /// On the web, with a file field of the page's own too.
  static const field =
      '<p><input type="file" id="field" aria-label="A file" onchange="Example.postMessage(this.files[0].name)"></p>';

  late final WebViewController web = WebViewController()
    ..setJavaScriptMode(JavaScriptMode.unrestricted)
    ..addJavaScriptChannel('Example', onMessageReceived: (m) => setState(() => said = 'Web view said: ${m.message}'))
    ..loadHtmlString(page);
  String said = 'Nothing from the web view yet';

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      // Dark in either theme: a test tells Flutter's bar from the page's white by it.
      appBar: AppBar(
        title: const Text('Web view'),
        backgroundColor: Colors.teal.shade900,
        foregroundColor: Colors.white,
      ),
      body: Column(
        children: [
          Padding(
            padding: const EdgeInsets.all(16),
            child: Semantics(identifier: 'webSaid', child: Text(said)),
          ),
          Expanded(
            child: kIsWeb
                ? pageView('$page$field', (m) => setState(() => said = 'Web view said: $m'))
                : WebViewWidget(controller: web),
          ),
        ],
      ),
    );
  }
}
