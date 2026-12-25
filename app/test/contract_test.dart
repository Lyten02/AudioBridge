import 'dart:convert';
import 'dart:io';

import 'package:audiobridge_ui/contract/command.dart';
import 'package:audiobridge_ui/contract/json.dart';
import 'package:audiobridge_ui/contract/message.dart';
import 'package:audiobridge_ui/contract/state.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  final dir = Directory('../docs/ui-contract');
  final states = [
    for (final file in dir.listSync().whereType<File>())
      if (file.uri.pathSegments.last.startsWith('state-')) file,
  ];
  List<Object?> list(String name) => jsonDecode(File('${dir.path}/$name').readAsStringSync()) as List<Object?>;

  test('the golden states exist', () => expect(states, isNotEmpty));

  for (final file in states) {
    test('parses ${file.uri.pathSegments.last}', () {
      expect(ServiceMessage.parse(file.readAsStringSync()), isA<StateMessage>());
    });
  }

  test('parses the golden events', () {
    for (final event in list('events.json')) {
      expect(ServiceMessage.parse(jsonEncode(event)), isNot(isA<UnknownMessage>()));
    }
  });

  test('commands encode to the golden requests', () {
    final golden = {for (final c in list('commands.json').cast<Map<String, Object?>>()) c['id']! as String: c};
    final phone = golden['4']!['target']! as String;
    final pc = golden['2']!['target']! as String;
    const headset = Headset(
      enabled: true,
      single: false,
      doubleTap: TapAction.playPause,
      tripleTap: TapAction.nothing,
      target: null,
    );
    final built = {
      '1': Command.set(selfTarget, SettingKey.volume, 40),
      '2': Command.set(pc, SettingKey.phoneOnly, true),
      '3': Command.set(pc, SettingKey.autostart, false),
      '4': Command.set(phone, SettingKey.muted, true),
      '5': Command.set(phone, SettingKey.headset, headset),
      '16': Command.set(selfTarget, SettingKey.mutedPcs, {
        ...(golden['16']!['value']! as List<Object?>).cast<String>(),
      }),
      '6': Command.set(selfTarget, SettingKey.micDefault, true),
      '7': Command.service(on: false),
      '8': Command.media(selfTarget, MediaAction.playPause),
      '9': Command.media(pc, MediaAction.next),
      '10': const Command.pairing(),
      '11': Command.unpair(pc),
      '12': const Command.wake(),
      '13': Command.setup(SetupStep.battery),
      '14': const Command.scan(),
      '15': const Command.quit(),
    };
    expect({for (final MapEntry(key: id, value: c) in built.entries) id: jsonDecode(c.encode(id))}, golden);
  });

  test('unknown fields are ignored; a mistyped known field and an unknown value name their path', () {
    Map<String, Object?> pc() => {
      'type': 'state',
      'service': true,
      'self': {
        'id': 'a',
        'name': 'PC',
        'kind': 'pc',
        'os': 'linux',
        'app': null,
        'link': null,
        'caps': <String>[],
        'settings': {'volume': 40, 'future': 1},
        'future': <String, Object?>{},
      },
      'peers': <Object?>[],
      'streams': {
        'pcAudio': {'state': 'idle', 'level': 0},
        'mic': {'state': 'off', 'reason': null, 'usedBy': <String>[]},
      },
      'media': null,
      'setup': <Object?>[],
    };
    ServiceMessage parse(Map<String, Object?> json) => ServiceMessage.parse(jsonEncode(json));
    Matcher failsAt(String path) => throwsA(isA<ContractException>().having((e) => e.path, 'path', path));

    final state = (parse(pc()) as StateMessage).state;
    expect(state.self.settings.volume, 40);
    expect(state.self.settings.headset, isNull);

    final mistyped = pc();
    (mistyped['self']! as Map<String, Object?>)['settings'] = {'volume': '40'};
    expect(() => parse(mistyped), failsAt('state.self.settings.volume'));

    final unknown = pc();
    (unknown['streams']! as Map<String, Object?>)['pcAudio'] = {'state': 'loud'};
    expect(() => parse(unknown), failsAt('state.streams.pcAudio.state'));
  });

  test('a level change alone is not a visible state change', () {
    final a = {
      'x': {'level': 0.1, 'state': 'playing'},
    };
    expect(
      sameJsonIgnoringLevels(a, {
        'x': {'level': 0.9, 'state': 'playing'},
      }),
      isTrue,
    );
    expect(
      sameJsonIgnoringLevels(a, {
        'x': {'level': 0.1, 'state': 'idle'},
      }),
      isFalse,
    );
  });
}
