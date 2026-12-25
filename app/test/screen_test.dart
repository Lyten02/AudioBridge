import 'package:audiobridge_ui/control/bridge_controller.dart';
import 'package:audiobridge_ui/link/fake_link.dart';
import 'package:audiobridge_ui/main.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

/// The path from a control on screen to the service and back.
void main() {
  Finder row(String label) => find.widgetWithText(SwitchListTile, label);

  testWidgets('a switch changes the setting by tap and by keyboard', (tester) async {
    tester.view.physicalSize = const Size(480, 4000);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(AudioBridgeApp(BridgeController(FakeLink.sample('state-phone-two-pcs'))));
    await tester.pumpAndSettle();
    bool mic() => tester.widget<SwitchListTile>(row('Микрофон телефона')).value;

    expect(mic(), isTrue);
    await tester.tap(row('Микрофон телефона'));
    await tester.pumpAndSettle();
    expect(mic(), isFalse);

    for (var i = 0; i < 5; i++) {
      await tester.sendKeyEvent(LogicalKeyboardKey.tab);
      await tester.pump();
    }
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.pumpAndSettle();
    expect(mic(), isTrue);
  });
}
