// Staff's app: join the team with the code a manager gave, then ask for
// leave and see when it is approved.

import 'dart:async';

import 'package:material_ui/material_ui.dart';

import 'shared.dart';

Future<void> main(List<String> args) async {
  WidgetsFlutterBinding.ensureInitialized();
  final t = await Texts.load();
  runApp(
    MaterialApp(
      title: 'Staff',
      theme: ThemeData(colorSchemeSeed: Colors.teal),
      home: StaffPage(server: Server(args), t: t),
    ),
  );
}

class StaffPage extends StatefulWidget {
  const StaffPage({super.key, required this.server, required this.t});
  final Server server;
  final Texts t;

  @override
  State<StaffPage> createState() => _StaffPageState();
}

class _StaffPageState extends State<StaffPage> {
  final name = TextEditingController();
  final code = TextEditingController();
  String? joined;
  bool badCode = false;
  int? request;
  bool approved = false;
  Timer? polling;

  @override
  void dispose() {
    polling?.cancel();
    super.dispose();
  }

  Future<void> join() async {
    try {
      final got = await widget.server('POST', '/api/join', {'code': code.text.trim(), 'name': name.text.trim()});
      setState(() {
        joined = got['name'] as String;
        badCode = false;
      });
    } catch (_) {
      setState(() => badCode = true);
    }
  }

  Future<void> askLeave() async {
    final got = await widget.server('POST', '/api/requests', {'name': joined, 'days': 2});
    setState(() => request = got['id'] as int);
    polling = Timer.periodic(const Duration(seconds: 2), (_) => check());
  }

  Future<void> check() async {
    try {
      final got = await widget.server('GET', '/api/requests');
      final mine = (got['items'] as List).cast<Map<String, dynamic>>().where((r) => r['id'] == request);
      if (mine.isNotEmpty && mine.first['approved'] == true && mounted) {
        polling?.cancel();
        setState(() => approved = true);
      }
    } catch (_) {
      // The next poll tries again.
    }
  }

  @override
  Widget build(BuildContext context) {
    final t = widget.t;
    return Scaffold(
      appBar: AppBar(title: const Text('Staff')),
      body: ListView(
        padding: const EdgeInsets.all(16),
        children: joined == null
            ? [
                Semantics(
                  identifier: 'name',
                  child: TextField(
                    controller: name,
                    decoration: InputDecoration(labelText: t('team.name')),
                  ),
                ),
                Semantics(
                  identifier: 'code',
                  child: TextField(
                    controller: code,
                    keyboardType: TextInputType.number,
                    decoration: InputDecoration(labelText: t('team.code')),
                  ),
                ),
                const SizedBox(height: 16),
                FilledButton(onPressed: join, child: Text(t('team.join'))),
                if (badCode) Text(t('team.badCode'), style: const TextStyle(color: Colors.red)),
              ]
            : [
                Text(t('team.welcome', {'name': joined!}), style: Theme.of(context).textTheme.titleLarge),
                const SizedBox(height: 16),
                if (request == null) FilledButton(onPressed: askLeave, child: Text(t('team.requestLeave'))),
                if (request != null)
                  Semantics(
                    identifier: 'requestState',
                    child: Text(approved ? t('team.request.approved') : t('team.request.waiting')),
                  ),
              ],
      ),
    );
  }
}
