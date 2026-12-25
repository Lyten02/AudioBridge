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
import 'ui/pairing_requests.dart';
import 'ui/theme.dart';

void main(List<String> args) {
  final LaunchOptions options;
  final ServiceLink link;
  try {
    options = LaunchOptions.parse(args);
    link = _openLink(options);
  } on Exception catch (e) {
    stderr.writeln('audiobridge-ui: $e\nusage: audiobridge-ui [--pair | --fake <sample|file.json>]');
    exit(2);
  }
  WidgetsFlutterBinding.ensureInitialized();
  LicenseRegistry.addLicense(() async* {
    yield LicenseEntryWithLineBreaks(['Onest'], await rootBundle.loadString('assets/fonts/Onest-OFL.txt'));
    yield LicenseEntryWithLineBreaks(['Phosphor Icons'], await rootBundle.loadString('assets/icons/LICENSE'));
  });
  if (Platform.isAndroid) SystemChrome.setEnabledSystemUIMode(SystemUiMode.edgeToEdge);
  runApp(AudioBridgeApp(BridgeController(link), pair: options.pair));
}

ServiceLink _openLink(LaunchOptions options) {
  if (options.fakeSample case final sample?) return FakeLink.sample(sample);
  return Platform.isAndroid ? AndroidLink() : LinuxSocketLink.standard();
}

class AudioBridgeApp extends StatelessWidget {
  const AudioBridgeApp(this.controller, {this.pair = false, super.key});

  final BridgeController controller;
  final bool pair;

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
    home: PairingRequests(controller, atStart: pair, child: Home(controller)),
  );
}
