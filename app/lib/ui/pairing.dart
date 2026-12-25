/// The QR code that pairs a phone with this PC. Its content is a secret: shown, never logged or stored.
library;

import 'package:material_ui/material_ui.dart';

import '../control/bridge_controller.dart';
import 'controls.dart';
import 'qr_view.dart';
import 'sheet.dart';
import 'theme.dart';

Future<void> showPairing(BuildContext context, BridgeController controller) => showSheet(
  context,
  (context) => Column(
    mainAxisSize: MainAxisSize.min,
    children: [
      const SheetTitle('Отсканируй в AudioBridge'),
      const SizedBox(height: 10),
      PairingCode(controller, size: 280),
    ],
  ),
);

class PairingCode extends StatefulWidget {
  const PairingCode(this.controller, {this.size = 208, super.key});

  final BridgeController controller;
  final double size;

  @override
  State<PairingCode> createState() => _PairingCodeState();
}

class _PairingCodeState extends State<PairingCode> {
  late Future<String> _uri = widget.controller.pairingUri();

  @override
  Widget build(BuildContext context) => Center(
    child: SizedBox.square(
      dimension: widget.size,
      child: FutureBuilder(
        future: _uri,
        builder: (context, uri) => switch (uri) {
          AsyncSnapshot(hasData: true, :final data?) => Semantics(
            image: true,
            label: 'QR-код для телефона',
            child: ClipRRect(
              borderRadius: BorderRadius.circular(AppSizes.controlRadius),
              child: QrView(data, size: widget.size),
            ),
          ),
          AsyncSnapshot(hasError: true) => Center(
            child: RoundButton(
              icon: 'arrow-clockwise',
              label: 'Показать QR-код снова',
              onPressed: () => setState(() => _uri = widget.controller.pairingUri()),
            ),
          ),
          _ => const SizedBox(),
        },
      ),
    ),
  );
}
