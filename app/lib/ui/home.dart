/// The screen of the app: the header with the main switch and, below it, the PC window or the phone screen,
/// or what is in the way (service off, service not answering).
library;

import 'package:material_ui/material_ui.dart';

import '../contract/command.dart';
import '../contract/state.dart';
import '../control/bridge_controller.dart';
import 'actions.dart';
import 'controls.dart';
import 'pairing.dart';
import 'pc_window.dart';
import 'phone_screen.dart';
import 'theme.dart';

class Home extends StatelessWidget {
  const Home(this.controller, {super.key});

  final BridgeController controller;

  @override
  Widget build(BuildContext context) {
    final actions = UiActions(controller);
    return ListenableBuilder(
      listenable: controller,
      builder: (context, _) => SafeArea(
        child: switch (controller.state) {
          final state? => _content(context, state, actions),
          null => switch (controller.status) {
            ServiceStatus.incompatible => const _Notice('Обнови AudioBridge'),
            ServiceStatus.offline => const _Notice('Служба не отвечает'),
            // Normally over in a moment.
            _ => const _Late(child: _Notice('Служба не отвечает')),
          },
        },
      ),
    );
  }

  Widget _content(BuildContext context, UiState state, UiActions actions) {
    final onPhone = state.self.kind == DeviceKind.phone;
    final side = onPhone ? 14.0 : 18.0;
    final padding = EdgeInsets.fromLTRB(side, onPhone ? 8 : 16, side, side);
    final header = Padding(
      padding: onPhone ? const EdgeInsets.fromLTRB(4, 0, 7, 10) : const EdgeInsets.fromLTRB(4, 0, 3, 14),
      child: Row(
        children: [
          Expanded(
            child: Semantics(
              header: true,
              child: Text('AudioBridge', style: onPhone ? AppText.phoneTitle : AppText.windowTitle),
            ),
          ),
          if (state.service && onPhone)
            RoundButton(icon: 'plus', label: 'Добавить компьютер', onPressed: () => actions.send(const Command.scan())),
          if (state.service && !onPhone && state.peers.isNotEmpty)
            RoundButton(
              icon: 'qr-code',
              label: 'Подключить телефон',
              onPressed: () => showPairing(context, controller),
            ),
          if (!onPhone) const SizedBox(width: 9),
          Pressable(
            label: 'AudioBridge',
            toggled: state.service,
            radius: AppSizes.buttonRadius,
            onPressed: () => actions.send(Command.service(on: !state.service)),
            child: SizedBox.square(
              dimension: AppSizes.target,
              child: Center(child: SwitchKnob(on: state.service)),
            ),
          ),
        ],
      ),
    );
    if (!state.service) {
      return Padding(
        padding: padding,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            header,
            Expanded(
              child: Center(
                child: PrimaryButton(
                  icon: 'power',
                  label: 'Включить',
                  onPressed: () => actions.send(Command.service(on: true)),
                ),
              ),
            ),
          ],
        ),
      );
    }
    return Align(
      alignment: Alignment.topCenter,
      child: ConstrainedBox(
        constraints: BoxConstraints(maxWidth: onPhone ? 560 : 960),
        child: SingleChildScrollView(
          padding: padding,
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              header,
              if (onPhone) PhoneScreen(state: state, actions: actions) else PcWindow(state: state, actions: actions),
            ],
          ),
        ),
      ),
    );
  }
}

class _Notice extends StatelessWidget {
  const _Notice(this.text);

  final String text;

  @override
  Widget build(BuildContext context) => Center(
    child: Column(
      mainAxisSize: MainAxisSize.min,
      spacing: AppSizes.gap,
      children: [
        const PhosphorIcon('warning', size: 28, color: AppColors.muted),
        Text(text, textAlign: TextAlign.center, style: AppText.medium),
      ],
    ),
  );
}

/// Shows [child] only when the wait got long.
class _Late extends StatefulWidget {
  const _Late({required this.child});

  final Widget child;

  @override
  State<_Late> createState() => _LateState();
}

class _LateState extends State<_Late> {
  late final _wait = Future<void>.delayed(const Duration(seconds: 2));

  @override
  Widget build(BuildContext context) => FutureBuilder(
    future: _wait,
    builder: (_, wait) => wait.connectionState == ConnectionState.done ? widget.child : const SizedBox(),
  );
}
