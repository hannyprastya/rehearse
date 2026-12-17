import 'package:flutter_test/flutter_test.dart';
import 'package:rehearse_driver/src/android_launch.dart';
import 'package:rehearse_driver/src/keys.dart';
import 'package:rehearse_driver/src/launch.dart';
import 'package:flutter/services.dart';

void main() {
  group('launch settings', () {
    const env = {
      'REHEARSE_URL': 'ws://127.0.0.1:4100/',
      'REHEARSE_TOKEN': 'secret',
      'REHEARSE_NAME': 'till',
      'PATH': '/bin',
    };

    test('started by hand, the driver stays off and the arguments pass through', () {
      final read = readLaunch({'PATH': '/bin'}, ['--server=http://localhost:8080']);
      expect(read.settings, isNull);
      expect(read.problem, isNull);
      expect(read.appArgs, ['--server=http://localhost:8080']);
    });

    test('from the environment, on a desktop', () {
      final read = readLaunch(env, ['--fast']);
      expect(read.settings!.url, Uri.parse('ws://127.0.0.1:4100/'));
      expect(read.settings!.name, 'till');
      expect(read.appArgs, ['--fast']);
      final dial = read.settings!.dialUri;
      expect(dial.queryParameters, {'token': 'secret', 'name': 'till'});
      expect(dial.host, '127.0.0.1');
      expect(dial.port, 4100);
    });

    test('from arguments, which win, and are taken out before the app sees them', () {
      final read = readLaunch(env, [
        'REHEARSE_URL=ws://localhost:5000/',
        '--server=x',
        'REHEARSE_NAME=manager',
        'REHEARSE_TOKEN=t2',
      ]);
      expect(read.settings!.url.port, 5000);
      expect(read.settings!.name, 'manager');
      expect(read.settings!.token, 't2');
      expect(read.appArgs, ['--server=x']);
    });

    test('a name and a token with characters a query needs escaped', () {
      final read = readLaunch({}, [
        'REHEARSE_URL=ws://127.0.0.1:1/',
        'REHEARSE_TOKEN=a+b&c',
        'REHEARSE_NAME=two words',
      ]);
      final dial = read.settings!.dialUri;
      expect(Uri.parse(dial.toString()).queryParameters, {'token': 'a+b&c', 'name': 'two words'});
    });

    test('half the settings is a problem, said, and the driver stays off', () {
      final read = readLaunch({'REHEARSE_URL': 'ws://127.0.0.1:1/'}, []);
      expect(read.settings, isNull);
      expect(read.problem, contains('REHEARSE_TOKEN and REHEARSE_NAME not given'));
    });

    test('the driver dials only this machine', () {
      for (final url in ['ws://10.0.0.5:4100/', 'ws://example.com:4100/', 'ws://128.0.0.1:1/']) {
        final read = readLaunch({...env, 'REHEARSE_URL': url}, []);
        expect(read.settings, isNull, reason: url);
        expect(read.problem, contains('dials only this machine'), reason: url);
      }
      for (final url in ['ws://localhost:1/', 'ws://[::1]:1/', 'ws://127.1.2.3:1/']) {
        expect(readLaunch({...env, 'REHEARSE_URL': url}, []).settings, isNotNull, reason: url);
      }
    });

    test("on a real iPhone, the Mac at the other end of its cable: checked before it is dialled", () {
      final read = readLaunch({...env, 'REHEARSE_URL': 'ws://[fd18:f6e4:b0c0::2]:61000/'}, []);
      expect(read.settings, isNotNull);
      expect(read.settings!.overCable, isTrue, reason: 'dialled only once the cable is found to lead there');
      expect(read.settings!.dialUri.host, 'fd18:f6e4:b0c0::2');
      expect(readLaunch(env, []).settings!.overCable, isFalse);
      for (final url in ['ws://[fe80::1]:1/', 'ws://[2001:db8::1]:1/', 'ws://fd.example.com:1/']) {
        expect(readLaunch({...env, 'REHEARSE_URL': url}, []).problem, contains('dials only this machine'), reason: url);
      }
    });

    test('an address that is not a WebSocket with a port is refused', () {
      for (final url in ['http://127.0.0.1:1/', 'ws://127.0.0.1/', 'not a url at all']) {
        expect(readLaunch({...env, 'REHEARSE_URL': url}, []).problem, contains('must be ws://'), reason: url);
      }
    });

    test('the token is never shown', () {
      expect(readLaunch(env, []).settings.toString(), isNot(contains('secret')));
    });

    test('the app\'s own arguments may come in the environment, as on iOS', () {
      final read = readLaunch({...env, 'REHEARSE_ARGS': '["--server=http://localhost:8080","a b"]'}, ['--fast']);
      expect(read.appArgs, ['--fast', '--server=http://localhost:8080', 'a b']);
      expect(read.settings, isNotNull);
      expect(readLaunch({...env, 'REHEARSE_ARGS': 'not a list'}, []).appArgs, isEmpty);
    });

    test('on the web, after the page address\'s #, as the runner writes it', () {
      final f = readFragment(
        'REHEARSE_URL=ws%3A%2F%2F127.0.0.1%3A4100%2F&REHEARSE_TOKEN=t0%20k%26&REHEARSE_NAME=till&REHEARSE_LOCALE=de-DE',
      );
      expect(f.values['REHEARSE_URL'], 'ws://127.0.0.1:4100/');
      expect(f.values['REHEARSE_TOKEN'], 't0 k&');
      expect(f.rest, '');
      final read = readLaunch(f.values, []);
      expect(read.settings!.name, 'till');
      expect(read.settings!.token, 't0 k&');
    });

    test('the page\'s own fragment is kept apart, to be put back', () {
      final f = readFragment('/sign-in&REHEARSE_URL=ws%3A%2F%2F127.0.0.1%3A1%2F&REHEARSE_TOKEN=t&REHEARSE_NAME=a');
      expect(f.rest, '/sign-in');
      expect(f.values.keys, ['REHEARSE_URL', 'REHEARSE_TOKEN', 'REHEARSE_NAME']);
      expect(readFragment('/home?tab=2').values, isEmpty);
      expect(readFragment('/home?tab=2').rest, '/home?tab=2');
      expect(readFragment('').values, isEmpty);
      expect(
        readFragment('REHEARSE_TOKEN=%zz').values['REHEARSE_TOKEN'],
        '%zz',
        reason: 'kept as given when not encoded',
      );
    });
  });

  group('settings from an Android intent', () {
    test('the values, and the arguments for the app itself', () {
      final s = parseIntentSettings({
        'REHEARSE_URL': 'ws://127.0.0.1:4100/',
        'REHEARSE_TOKEN': 't',
        'REHEARSE_NAME': 'till',
        'REHEARSE_ARGS': ['--server=x', 7],
      })!;
      expect(s.args, ['--server=x']);
      final read = readLaunch(s.values, s.args);
      expect(read.settings!.name, 'till');
      expect(read.appArgs, ['--server=x']);
    });

    test('none: an app started by hand, or a build without the Android part', () {
      expect(parseIntentSettings(null), isNull);
      expect(parseIntentSettings(<String, Object?>{}), isNull);
      expect(parseIntentSettings('nonsense'), isNull);
    });
  });

  group("the app's view on the screen", () {
    test('away from the corner: where it starts', () {
      final o = parseViewOrigin([0, 1213])!;
      expect([o.x, o.y], [0.0, 1213.0]);
    });

    test("at the corner, or no answer: none, the screen's own pixels", () {
      expect(parseViewOrigin([0, 0]), isNull);
      expect(parseViewOrigin(null), isNull);
      expect(parseViewOrigin([1]), isNull);
      expect(parseViewOrigin(['a', 2]), isNull);
    });
  });

  group('keys', () {
    test('a named key', () {
      final c = Chord.parse('enter');
      expect(c.isPlainEnter, isTrue);
      expect(Chord.parse('Escape').key.logical, LogicalKeyboardKey.escape);
    });

    test('a shortcut: modifiers, then the key', () {
      final c = Chord.parse('ctrl+shift+s');
      expect(c.modifiers.map((m) => m.logical), [LogicalKeyboardKey.controlLeft, LogicalKeyboardKey.shiftLeft]);
      expect(c.key.logical, LogicalKeyboardKey.keyS);
      expect(c.key.physical, PhysicalKeyboardKey.keyS);
      expect(c.key.character, isNull, reason: 'with ctrl held, s types nothing');
      expect(Chord.parse('shift+a').key.character, 'a');
      expect(Chord.parse('7').key.physical, PhysicalKeyboardKey.digit7);
    });

    test('a key Rehearse does not know is said plainly', () {
      expect(() => Chord.parse('hyper+s'), throwsA(isA<FormatException>()));
      expect(() => Chord.parse('ctrl+'), throwsA(isA<FormatException>()));
      expect(() => Chord.parse('banana'), throwsA(isA<FormatException>()));
    });
  });
}
