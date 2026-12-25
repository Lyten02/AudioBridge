import 'dart:convert';
import 'dart:io';

import 'package:audiobridge_ui/contract/command.dart';
import 'package:audiobridge_ui/control/bridge_controller.dart';
import 'package:audiobridge_ui/control/drag_value.dart';
import 'package:audiobridge_ui/link/fake_link.dart';
import 'package:audiobridge_ui/link/linux_socket_link.dart';
import 'package:flutter_test/flutter_test.dart';

Future<void> until(bool Function() condition) async {
  final deadline = DateTime.now().add(const Duration(seconds: 5));
  while (!condition()) {
    if (DateTime.now().isAfter(deadline)) fail('condition not reached');
    await Future<void>.delayed(const Duration(milliseconds: 5));
  }
}

void main() {
  testWidgets('a drag sends at most 20 commands per second and ends on the last value', (tester) async {
    final sent = <int>[];
    final value = DragValue(0, sent.add);
    for (var v = 1; v <= 100; v++) {
      value.drag(v);
      await tester.pump(const Duration(milliseconds: 10));
    }
    value.dragEnd(100);
    await tester.pump(const Duration(milliseconds: 100));
    expect(sent.length, inInclusiveRange(15, 22));
    expect(sent.last, 100);
    value.dispose();
  });

  testWidgets('the service cannot move the handle during a drag; it takes over once it confirms', (tester) async {
    final value = DragValue(10, (_) {});
    value.drag(60);
    value.remote(12);
    expect(value.value, 60);
    value.dragEnd(70);
    value.remote(60);
    expect(value.value, 70, reason: 'the echo of an intermediate value');
    value.remote(70);
    value.remote(30);
    expect(value.value, 30);
    value.dispose();
  });

  testWidgets('a refused drag falls back to the service value', (tester) async {
    final value = DragValue(10, (_) {});
    value.dragEnd(70);
    await tester.pump(const Duration(milliseconds: 1100));
    expect(value.value, 10);
    value.dispose();
  });

  test('a command against a sample changes the state; an unsupported key is refused', () async {
    final link = FakeLink.sample('state-pc-phone');
    final controller = BridgeController(link);
    await until(() => controller.state != null);
    final phone = controller.state!.peers.single;
    await controller.send(Command.set(phone.id, SettingKey.volume, 7));
    await until(() => controller.state!.peers.single.settings.volume == 7);
    await expectLater(
      controller.send(Command.set(phone.id, 'nonsense', true)),
      throwsA(isA<CommandFailure>().having((e) => e.code, 'code', 'unsupported')),
    );
    controller.dispose();
  });

  test('the socket link survives a restart of the service', () async {
    final dir = await Directory.systemTemp.createTemp('ab-ui-test');
    addTearDown(() => dir.delete(recursive: true));
    final address = InternetAddress('${dir.path}/ui.sock', type: InternetAddressType.unix);
    final sample = jsonEncode(jsonDecode(FakeLink.findSample('state-pc-phone').readAsStringSync()));

    final controller = BridgeController(LinuxSocketLink(address.address));
    addTearDown(controller.dispose);
    await until(() => controller.status == ServiceStatus.offline);

    for (var run = 0; run < 2; run++) {
      final server = await ServerSocket.bind(address, 0);
      final clients = <Socket>[];
      server.listen((client) {
        clients.add(client);
        client.write('{"type":"hello","api":1,"app":"0","self":"x"}\n$sample\n');
        client.cast<List<int>>().transform(utf8.decoder).transform(const LineSplitter()).listen((line) {
          final id = (jsonDecode(line) as Map<String, Object?>)['id'];
          client.write('{"type":"ok","re":"$id"}\n');
        });
      });
      await until(() => controller.status == ServiceStatus.ready);
      await controller.send(Command.set(selfTarget, SettingKey.muted, true));
      for (final client in clients) {
        client.destroy();
      }
      await server.close();
      await until(() => controller.status == ServiceStatus.offline);
      final file = File(address.address);
      if (file.existsSync() || FileSystemEntity.typeSync(address.address) != FileSystemEntityType.notFound) {
        await file.delete();
      }
    }
  });
}
