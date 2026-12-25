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
import 'ui/actions.dart';
import 'ui/home.dart';
import 'ui/theme.dart';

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
  if (Platform.isAndroid) SystemChrome.setEnabledSystemUIMode(SystemUiMode.edgeToEdge);
  runApp(AudioBridgeApp(BridgeController(link)));
}

ServiceLink _openLink(LaunchOptions options) {
  if (options.fakeSample case final sample?) return FakeLink.sample(sample);
  return Platform.isAndroid ? AndroidLink() : LinuxSocketLink.standard();
}

class AudioBridgeApp extends StatelessWidget {
  const AudioBridgeApp(this.controller, {super.key});

  final BridgeController controller;

  @override
  Widget build(BuildContext context) => MaterialApp(
    title: 'AudioBridge',
    debugShowCheckedModeBanner: false,
    scaffoldMessengerKey: messengerKey,
    theme: appTheme(),
    builder: (context, navigator) => AnnotatedRegion(
      value: const SystemUiOverlayStyle(
        statusBarColor: Color(0x00000000),
        statusBarIconBrightness: Brightness.light,
        systemNavigationBarColor: Color(0x00000000),
        systemNavigationBarIconBrightness: Brightness.light,
        systemNavigationBarContrastEnforced: false,
      ),
      child: Scaffold(body: navigator),
    ),
    home: Home(controller),
  );
}
