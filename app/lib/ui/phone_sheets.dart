/// Sheets of the phone: settings of one PC and the headset buttons. They stay live while open and close when what
/// they are about is gone.
library;

import 'package:material_ui/material_ui.dart';

import '../contract/command.dart';
import '../contract/state.dart';
import '../control/bridge_controller.dart';
import 'actions.dart';
import 'controls.dart';
import 'device_card.dart';
import 'device_controls.dart';
import 'labels.dart';
import 'sheet.dart';
import 'theme.dart';

Future<void> showPcSheet(BuildContext context, UiActions actions, String pcId) => showSheet(
  context,
  (context) => _Live(actions.controller, (context, state) {
    final pc = state.device(pcId);
    if (pc == null) return null;
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        DeviceHeader(icon: pc.icon, title: pc.name, subtitle: pc.link?.label),
        const SizedBox(height: 14),
        if (pc.connected) ...[
          DeviceVolume(state: state, device: pc, actions: actions, icon: 'speaker-high'),
          const SizedBox(height: AppSizes.smallGap),
        ],
        PcSwitches(state: state, pc: pc, actions: actions),
        ActionRow(
          icon: 'trash',
          label: 'Удалить компьютер',
          color: AppColors.danger,
          onPressed: () => _unpair(context, actions, pc),
        ),
      ],
    );
  }),
);

/// Asks first: getting the PC back takes its QR code.
Future<void> _unpair(BuildContext context, UiActions actions, Device pc) async {
  final confirmed = await showSheet<bool>(
    context,
    (context) => Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        SheetTitle('Удалить ${pc.name}?'),
        ActionRow(
          icon: 'trash',
          label: 'Удалить',
          color: AppColors.danger,
          onPressed: () => Navigator.pop(context, true),
        ),
        ActionRow(icon: 'x', label: 'Отмена', onPressed: () => Navigator.pop(context)),
      ],
    ),
  );
  if (confirmed == true) await actions.send(Command.unpair(pc.id));
}

Future<void> showHeadsetSheet(BuildContext context, UiActions actions) => showSheet(
  context,
  (context) => _Live(actions.controller, (context, state) {
    final headset = state.self.settings.headset;
    if (headset == null) return null;
    return HeadsetControls(state: state, phone: state.self, headset: headset, actions: actions);
  }),
);

class _Live extends StatefulWidget {
  const _Live(this.controller, this.builder);

  final BridgeController controller;

  /// Null = nothing left to show: the sheet closes.
  final Widget? Function(BuildContext context, UiState state) builder;

  @override
  State<_Live> createState() => _LiveState();
}

class _LiveState extends State<_Live> {
  bool _closing = false;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: widget.controller,
    builder: (context, _) {
      final state = widget.controller.state;
      final content = state == null || !state.service ? null : widget.builder(context, state);
      if (content == null && !_closing) {
        _closing = true;
        final route = ModalRoute.of(context)!;
        // Not pop(): another sheet may be on top of this one.
        WidgetsBinding.instance.addPostFrameCallback((_) {
          if (route.isActive) route.navigator?.removeRoute(route);
        });
      }
      return content ?? const SizedBox();
    },
  );
}
