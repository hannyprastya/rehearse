// The manager's app: invite someone (a code to pass on), and approve the
// leave staff ask for, which takes the device's PIN.

import 'dart:async';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import 'shared.dart';

Future<void> main(List<String> args) async {
  WidgetsFlutterBinding.ensureInitialized();
  final t = await Texts.load();
  runApp(
    MaterialApp(
      title: 'Manager',
      theme: ThemeData(colorSchemeSeed: Colors.indigo),
      home: ManagerPage(server: Server(args), t: t),
    ),
  );
}

class ManagerPage extends StatefulWidget {
  const ManagerPage({super.key, required this.server, required this.t});
  final Server server;
  final Texts t;

  @override
  State<ManagerPage> createState() => _ManagerPageState();
}

class _ManagerPageState extends State<ManagerPage> {
  static const device = MethodChannel('team/device');
  String? code;
  List<Map<String, dynamic>> requests = [];
  String? refused;
  Timer? polling;

  @override
  void initState() {
    super.initState();
    refresh();
    polling = Timer.periodic(const Duration(seconds: 2), (_) => refresh());
  }

  @override
  void dispose() {
    polling?.cancel();
    super.dispose();
  }

  Future<void> refresh() async {
    try {
      final got = await widget.server('GET', '/api/requests');
      if (mounted) setState(() => requests = (got['items'] as List).cast<Map<String, dynamic>>());
    } catch (_) {
      // The next poll tries again.
    }
  }

  Future<void> invite() async {
    final got = await widget.server('POST', '/api/invitations');
    setState(() => code = got['code'] as String);
  }

  Future<void> approve(int id) async {
    final answer = await device.invokeMethod<String>('confirm');
    if (answer != 'approved') {
      setState(() => refused = widget.t('team.notApproved'));
      return;
    }
    await widget.server('POST', '/api/requests/$id/approve');
    setState(() => refused = null);
    await refresh();
  }

  @override
  Widget build(BuildContext context) {
    final t = widget.t;
    return Scaffold(
      appBar: AppBar(title: const Text('Manager')),
      body: ListView(
        padding: const EdgeInsets.all(16),
        children: [
          FilledButton(onPressed: invite, child: Text(t('team.invite'))),
          if (code != null)
            Semantics(identifier: 'inviteCode', value: code, child: Text(t('team.inviteCode', {'code': code!}))),
          const SizedBox(height: 24),
          Text(t('team.requests'), style: Theme.of(context).textTheme.titleMedium),
          if (requests.isEmpty) Text(t('team.noRequests')),
          for (final r in requests)
            ListTile(
              title: Text(t('team.leave', {'name': r['name'] as Object, 'days': r['days'] as Object})),
              trailing: r['approved'] == true
                  ? Text(t('team.approved'))
                  : Semantics(
                      identifier: 'approve',
                      child: FilledButton(onPressed: () => approve(r['id'] as int), child: Text(t('team.approve'))),
                    ),
            ),
          if (refused != null) Text(refused!, style: const TextStyle(color: Colors.red)),
        ],
      ),
    );
  }
}
