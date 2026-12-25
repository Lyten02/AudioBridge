/// The PC window: this computer on the left, the phone on the right, the player below. Narrow windows stack them.
library;

import 'package:material_ui/material_ui.dart';

import '../contract/command.dart';
import '../contract/state.dart';
import 'actions.dart';
import 'controls.dart';
import 'device_card.dart';
import 'device_controls.dart';
import 'labels.dart';
import 'pairing.dart';
import 'theme.dart';

class PcWindow extends StatelessWidget {
  const PcWindow({required this.state, required this.actions, super.key});

  final UiState state;
  final UiActions actions;

  @override
  Widget build(BuildContext context) {
    final self = state.self;
    final cards = [
      DeviceCard(
        icon: self.icon,
        title: 'Этот компьютер',
        subtitle: self.name,
        children: [
          DeviceVolume(state: state, device: self, actions: actions, icon: 'speaker-high'),
          const SizedBox(height: AppSizes.smallGap),
          PcSwitches(state: state, pc: self, actions: actions),
        ],
      ),
      if (state.peers.isEmpty)
        DeviceCard(
          icon: 'device-mobile',
          title: 'Телефон',
          subtitle: 'Отсканируй в AudioBridge',
          children: [PairingCode(actions.controller)],
        ),
      for (final phone in state.peers) _phone(phone),
    ];
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      spacing: AppSizes.gap,
      children: [
        if (MediaQuery.sizeOf(context).width < AppSizes.wide)
          ...cards
        else
          IntrinsicHeight(
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              spacing: AppSizes.gap,
              children: [for (final card in cards) Expanded(child: card)],
            ),
          ),
        if (state.media case final media?)
          Container(
            padding: const EdgeInsets.fromLTRB(20, 12, 14, 12),
            decoration: BoxDecoration(color: AppColors.card, borderRadius: BorderRadius.circular(AppSizes.cardRadius)),
            child: DeviceMedia(state: state, media: media, actions: actions),
          ),
      ],
    );
  }

  Widget _phone(Device phone) {
    final mic = phone.shown(SettingKey.mic, phone.settings.mic);
    final headset = phone.shown(SettingKey.headset, phone.settings.headset);
    return DeviceCard(
      key: ValueKey(phone.id),
      icon: phone.icon,
      title: phone.name,
      subtitle: phone.link?.label,
      dimmed: !phone.connected && phone.link?.state != LinkState.connecting,
      children: [
        if (phone.connected) ...[
          DeviceVolume(state: state, device: phone, actions: actions, icon: 'headphones'),
          const SizedBox(height: AppSizes.smallGap),
          if (mic != null)
            SwitchRow(
              label: 'Микрофон',
              note: state.mic.noteOnPc,
              value: mic && state.self.settings.mic != false,
              onChanged: (on) => actions.setMicOnPc(state, phone, on),
            ),
          if (headset != null) HeadsetControls(state: state, phone: phone, headset: headset, actions: actions),
        ],
      ],
    );
  }
}
