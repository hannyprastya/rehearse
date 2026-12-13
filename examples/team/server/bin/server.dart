// The team's server: a manager invites, staff join with the code, staff ask
// for leave, and the manager approves. Small on purpose: what Rehearse's
// flows need, and nothing else. Its data is a JSON file beside it.
//
//   server --reset               no members, no requests, and exits
//   server [--port 8081]         serves it
//
// GET  /health                         ok
// POST /api/invitations                a new code: { code }
// POST /api/join                       { code, name } → the member
// POST /api/requests                   { name, days } → the request
// GET  /api/requests                   every request, newest first
// POST /api/requests/<id>/approve      the request, approved
// POST /api/login                      { user, password } → { token }
// GET  /api/team                       the members (a manager's token)

import 'dart:convert';
import 'dart:io';
import 'dart:math';

final File db = File('${File(Platform.script.toFilePath()).parent.path}/team.json');

Map<String, dynamic> empty() => {'codes': <String>[], 'members': <Object>[], 'requests': <Object>[]};

Map<String, dynamic> load() => db.existsSync() ? jsonDecode(db.readAsStringSync()) as Map<String, dynamic> : empty();

void save(Map<String, dynamic> data) => db.writeAsStringSync(const JsonEncoder.withIndent('  ').convert(data));

Future<void> main(List<String> args) async {
  if (args.contains('--reset')) {
    save(empty());
    stdout.writeln('reset: ${db.path}');
    return;
  }
  final at = args.indexOf('--port');
  final port = at >= 0 && at + 1 < args.length ? int.parse(args[at + 1]) : 8081;
  final tokens = <String>{};
  final random = Random.secure();
  final server = await HttpServer.bind(InternetAddress.loopbackIPv4, port);
  stdout.writeln('serving on http://localhost:$port');

  await for (final req in server) {
    final res = req.response..headers.contentType = ContentType.json;
    void send(int status, Object body) => res
      ..statusCode = status
      ..write(jsonEncode(body))
      ..close();
    try {
      final data = load();
      final path = req.uri.pathSegments;
      final post = req.method == 'POST';
      final text = post ? await utf8.decoder.bind(req).join() : '';
      // A POST may come with no body (a new invitation needs nothing).
      final body = text.trim().isEmpty ? <String, dynamic>{} : jsonDecode(text) as Map<String, dynamic>;
      final requests = (data['requests'] as List).cast<Map<String, dynamic>>();
      if (req.uri.path == '/health') {
        send(200, {'ok': true});
      } else if (req.uri.path == '/api/invitations' && post) {
        final code = (100000 + random.nextInt(900000)).toString();
        (data['codes'] as List).add(code);
        save(data);
        send(201, {'code': code});
      } else if (req.uri.path == '/api/join' && post) {
        final codes = data['codes'] as List;
        final name = '${body['name'] ?? ''}'.trim();
        if (!codes.remove(body['code']) || name.isEmpty) {
          send(400, {'error': 'that code is not an invitation'});
          continue;
        }
        final member = {'name': name, 'joined': DateTime.now().toUtc().toIso8601String()};
        (data['members'] as List).add(member);
        save(data);
        send(201, member);
      } else if (req.uri.path == '/api/requests' && post) {
        final request = {'id': requests.length + 1, 'name': body['name'], 'days': body['days'], 'approved': false};
        requests.add(request);
        save(data);
        send(201, request);
      } else if (req.uri.path == '/api/requests' && req.method == 'GET') {
        send(200, {'items': requests.reversed.toList()});
      } else if (path.length == 4 && path[1] == 'requests' && path[3] == 'approve' && post) {
        final id = int.tryParse(path[2]);
        final found = requests.where((r) => r['id'] == id);
        if (found.isEmpty) {
          send(404, {'error': 'no such request'});
          continue;
        }
        found.first['approved'] = true;
        save(data);
        send(200, found.first);
      } else if (req.uri.path == '/api/login' && post) {
        if (body['user'] != 'manager' || body['password'] != 'manager-demo') {
          send(401, {'error': 'wrong user or password'});
          continue;
        }
        final token = List.generate(16, (_) => random.nextInt(16).toRadixString(16)).join();
        tokens.add(token);
        send(200, {'token': token});
      } else if (req.uri.path == '/api/team' && req.method == 'GET') {
        final auth = req.headers.value('authorization') ?? '';
        if (!tokens.contains(auth.replaceFirst('Bearer ', ''))) {
          send(401, {'error': 'sign in as the manager'});
          continue;
        }
        send(200, {'members': data['members']});
      } else {
        send(404, {'error': 'no such path'});
      }
    } catch (e) {
      send(400, {'error': '$e'});
    }
  }
}
