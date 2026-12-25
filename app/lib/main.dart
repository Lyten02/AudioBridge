import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import 'control/bridge_controller.dart';
import 'launch_options.dart';
import 'link/android_link.dart';
import 'link/fake_link.dart';
import 'link/linux_socket_link.dart';
import 'link/service_link.dart';
import 'screen/home_screen.dart';

void main(List<String> args) {
  final ServiceLink link;
  try {
    link = _openLink(LaunchOptions.parse(args));
  } on Exception catch (e) {
    stderr.writeln('audiobridge-ui: $e\nusage: audiobridge-ui [--fake <sample|file.json>]');
    exit(2);
  }
  WidgetsFlutterBinding.ensureInitialized();
  LicenseRegistry.addLicense(() async* {
    yield LicenseEntryWithLineBreaks(['Onest'], await rootBundle.loadString('assets/fonts/Onest-OFL.txt'));
    yield LicenseEntryWithLineBreaks(['Phosphor Icons'], await rootBundle.loadString('assets/icons/LICENSE'));
  });
  runApp(AudioBridgeApp(BridgeController(link)));
}

ServiceLink _openLink(LaunchOptions options) {
  if (options.fakeSample case final sample?) return FakeLink.sample(sample);
  return Platform.isAndroid ? AndroidLink() : LinuxSocketLink.standard();
}

class AudioBridgeApp extends StatelessWidget {
  const AudioBridgeApp(this.controller, {super.key});

  final BridgeController controller;

  static ThemeData _theme(Brightness brightness) => ThemeData(
    fontFamily: 'Onest',
    colorScheme: ColorScheme.fromSeed(seedColor: const Color(0xFF3D2BD6), brightness: brightness),
  );

  @override
  Widget build(BuildContext context) => MaterialApp(
    title: 'AudioBridge',
    debugShowCheckedModeBanner: false,
    theme: _theme(Brightness.light),
    darkTheme: _theme(Brightness.dark),
    home: HomeScreen(controller),
  );
}
