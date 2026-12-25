import 'dart:convert';

import 'package:audiobridge_ui/control/bridge_controller.dart';
import 'package:audiobridge_ui/link/fake_link.dart';
import 'package:audiobridge_ui/main.dart';
import 'package:audiobridge_ui/ui/controls.dart';
import 'package:audiobridge_ui/ui/volume_bar.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

/// The path from a control on screen to the service and back.
void main() {
  // Sizes depend on the real font; tests have a much wider one.
  setUpAll(() => (FontLoader('Onest')..addFont(rootBundle.load('assets/fonts/Onest.ttf'))).load());

  Map<String, dynamic> sample(String name) =>
      jsonDecode(FakeLink.findSample(name).readAsStringSync()) as Map<String, dynamic>;

  Future<FakeLink> show(WidgetTester tester, Map<String, dynamic> state, Size size, {double textScale = 1}) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    tester.platformDispatcher.textScaleFactorTestValue = textScale;
    addTearDown(tester.view.reset);
    addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
    final link = FakeLink(jsonEncode(state));
    await tester.pumpWidget(AudioBridgeApp(BridgeController(link)));
    await tester.pumpAndSettle();
    return link;
  }

  const pcWindow = Size(728, 592);
  const phoneScreen = Size(393, 873);
  Finder bar(String label) => find.byWidgetPredicate((w) => w is VolumeBar && w.label == label);
  VolumeBar shown(WidgetTester tester, String label) => tester.widget(bar(label));
  Offset iconOf(WidgetTester tester, Finder bar) => tester.getTopLeft(bar) + const Offset(24, 26);
  List<Object?> keys(FakeLink link) => [for (final c in link.commands) c['key']];

  testWidgets('the icon of a volume bar mutes and unmutes that device only', (tester) async {
    final link = await show(tester, sample('state-phone-two-pcs'), phoneScreen);
    expect(shown(tester, 'Громкость').muted, isFalse);
    await tester.tapAt(iconOf(tester, bar('Громкость')));
    await tester.pumpAndSettle();
    expect(shown(tester, 'Громкость').muted, isTrue);
    expect(shown(tester, 'Громкость').value, 45);
    expect(shown(tester, 'Наушники').muted, isFalse);
    await tester.tapAt(iconOf(tester, bar('Громкость')));
    await tester.pumpAndSettle();
    expect(shown(tester, 'Громкость').muted, isFalse);
    expect(keys(link), ['muted', 'muted']);
  });

  testWidgets("the phone's own icon mutes every PC", (tester) async {
    final state = sample('state-phone-two-pcs');
    final link = await show(tester, state, phoneScreen);
    await tester.tapAt(iconOf(tester, bar('Наушники')));
    await tester.pumpAndSettle();
    expect(shown(tester, 'Наушники').muted, isTrue);
    expect(link.commands.single['value'], unorderedEquals([for (final p in state['peers'] as List) p['id']]));
  });

  testWidgets('settings outside caps are not on screen', (tester) async {
    final state = sample('state-pc-phone');
    (state['self']['caps'] as List).remove('phoneOnly');
    (state['peers'][0]['caps'] as List)
      ..remove('headset')
      ..remove('volume');
    await show(tester, state, pcWindow);
    expect(find.text('Автозапуск'), findsOneWidget);
    expect(find.text('Только на телефоне'), findsNothing);
    expect(find.text('Кнопки наушников'), findsNothing);
    expect(bar('Громкость'), findsOneWidget);
  });

  testWidgets('scrolling that starts on a volume bar does not change the volume; a sideways drag does', (tester) async {
    final link = await show(tester, sample('state-phone-two-pcs'), const Size(393, 300));
    final before = tester.getTopLeft(bar('Наушники')).dy;
    await tester.drag(bar('Наушники'), const Offset(6, -80));
    await tester.pumpAndSettle();
    expect(tester.getTopLeft(bar('Наушники')).dy, lessThan(before));
    expect(link.commands, isEmpty);

    await tester.drag(bar('Наушники'), const Offset(100, 4));
    await tester.pumpAndSettle();
    expect(shown(tester, 'Наушники').value, greaterThan(70));
    expect(keys(link).toSet(), {'volume'});
  });

  testWidgets('the taps show with a single earbud only', (tester) async {
    await show(tester, sample('state-pc-phone'), pcWindow);
    expect(find.text('2 касания'), findsNothing);
    await tester.tap(find.text('Один наушник'));
    await tester.pumpAndSettle();
    expect(find.text('2 касания'), findsOneWidget);
    expect(tester.state<ScrollableState>(find.byType(Scrollable).first).position.maxScrollExtent, 0);

    await tester.tap(find.text('3 касания'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Громкость +'));
    await tester.pumpAndSettle();
    expect(find.text('Громкость +'), findsOneWidget);
  });

  testWidgets('keyboard: arrows change the volume, Space presses, Esc closes a sheet', (tester) async {
    await show(tester, sample('state-phone-two-pcs'), phoneScreen);
    Future<void> press(LogicalKeyboardKey key) async {
      await tester.sendKeyEvent(key);
      await tester.pumpAndSettle();
    }

    Future<void> focus(bool Function(BuildContext) on) async {
      for (var i = 0; i < 20; i++) {
        await press(LogicalKeyboardKey.tab);
        final context = primaryFocus?.context;
        if (context != null && on(context)) return;
      }
      fail('Tab does not reach it');
    }

    await focus((c) => c.findAncestorWidgetOfExactType<VolumeBar>()?.label == 'Наушники');
    await press(LogicalKeyboardKey.arrowRight);
    expect(shown(tester, 'Наушники').value, 65);
    await focus((c) => c.findAncestorWidgetOfExactType<Tile>()?.text == 'Кнопки');
    await press(LogicalKeyboardKey.space);
    expect(find.text('Какой компьютер'), findsOneWidget);
    await press(LogicalKeyboardKey.escape);
    expect(find.text('Какой компьютер'), findsNothing);
  });

  testWidgets('touch targets, labels and large text', (tester) async {
    final semantics = tester.ensureSemantics();
    for (final (name, size) in [('state-phone-two-pcs', phoneScreen), ('state-pc-phone', const Size(393, 1000))]) {
      await show(tester, sample(name), size, textScale: 1.3);
      expect(tester.takeException(), isNull);
      await expectLater(tester, meetsGuideline(androidTapTargetGuideline));
      await expectLater(tester, meetsGuideline(labeledTapTargetGuideline));
      await tester.pumpWidget(const SizedBox());
    }
    semantics.dispose();
  });
}
