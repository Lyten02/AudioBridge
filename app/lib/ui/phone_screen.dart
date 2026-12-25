/// The phone screen: its own controls and one card per paired PC, one of them open.
library;

import 'package:material_ui/material_ui.dart';

import '../contract/command.dart';
import '../contract/state.dart';
import 'actions.dart';
import 'controls.dart';
import 'device_card.dart';
import 'device_controls.dart';
import 'labels.dart';
import 'phone_sheets.dart';
import 'theme.dart';

class PhoneScreen extends StatefulWidget {
  const PhoneScreen({required this.state, required this.actions, super.key});

  final UiState state;
  final UiActions actions;

  @override
  State<PhoneScreen> createState() => _PhoneScreenState();
}

class _PhoneScreenState extends State<PhoneScreen> {
  /// The PC the user opened; without one, or when it is gone, the first connected PC is open.
  String? _openId;

  UiState get state => widget.state;
  UiActions get actions => widget.actions;

  @override
  Widget build(BuildContext context) {
    final connected = state.peers.where((pc) => pc.connected);
    final open = connected.where((pc) => pc.id == _openId).firstOrNull ?? connected.firstOrNull;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      spacing: 10,
      children: [
        if (state.setup.isNotEmpty) _setup(),
        if (state.peers.isEmpty)
          Padding(
            padding: const EdgeInsets.symmetric(vertical: 24),
            child: Center(
              child: PrimaryButton(
                icon: 'qr-code',
                label: 'Добавить компьютер',
                onPressed: () => actions.send(const Command.scan()),
              ),
            ),
          )
        else
          _self(context),
        for (final pc in state.peers) _pc(context, pc, open: pc == open),
      ],
    );
  }

  Widget _setup() => DeviceCard(
    title: 'Разреши',
    compact: true,
    children: [
      TileGrid(
        children: [
          for (final step in state.setup)
            Tile(
              icon: step.icon,
              text: step.label,
              label: 'Разрешить: ${step.label}',
              on: false,
              toggles: false,
              onPressed: () => actions.send(Command.setup(step)),
            ),
        ],
      ),
    ],
  );

  Widget _self(BuildContext context) {
    final self = state.self;
    final mic = self.shown(SettingKey.mic, self.settings.mic);
    final headset = self.shown(SettingKey.headset, self.settings.headset);
    final blocked = mic == true ? state.mic.noteOnPhone : null;
    return DeviceCard(
      children: [
        DeviceVolume(state: state, device: self, actions: actions, icon: 'headphones', label: 'Наушники'),
        const SizedBox(height: AppSizes.smallGap),
        TileGrid(
          children: [
            if (mic != null)
              Tile(
                icon: blocked == null ? 'microphone' : 'microphone-slash',
                text: blocked ?? 'Микрофон',
                label: blocked == null ? null : 'Микрофон: $blocked',
                on: mic && blocked == null,
                onPressed: () => state.mic.reason == MicBlock.permission && mic
                    ? actions.send(Command.setup(SetupStep.microphone))
                    : actions.set(state, self, SettingKey.mic, !mic),
              ),
            if (headset != null)
              Tile(
                icon: 'hand-tap',
                text: 'Кнопки',
                label: 'Кнопки наушников, ${headset.enabled ? 'включены' : 'выключены'}',
                on: headset.enabled,
                toggles: false,
                onPressed: () => showHeadsetSheet(context, actions),
              ),
          ],
        ),
      ],
    );
  }

  Widget _pc(BuildContext context, Device pc, {required bool open}) {
    final link = pc.link?.state;
    final settings = RoundButton(
      icon: 'sliders-horizontal',
      label: 'Настройки компьютера',
      onPressed: () => showPcSheet(context, actions, pc.id),
    );
    final audio = pc.shown(SettingKey.audio, pc.settings.audio);
    final phoneOnly = pc.shown(SettingKey.phoneOnly, pc.settings.phoneOnly);
    final media = state.media?.peer == pc.id ? state.media : null;
    return DeviceCard(
      key: ValueKey(pc.id),
      icon: pc.icon,
      title: pc.name,
      subtitle: pc.link?.label,
      compact: true,
      dimmed: link == LinkState.offline || link == LinkState.dormant,
      trailing: open ? settings : null,
      onPressed: open
          ? null
          : pc.connected
          ? () => setState(() => _openId = pc.id)
          : () {
              // Unreachable: look for it now, and offer to remove it.
              actions.send(const Command.wake());
              showPcSheet(context, actions, pc.id);
            },
      children: [
        if (open) ...[
          DeviceVolume(state: state, device: pc, actions: actions, icon: 'speaker-high'),
          if (audio != null || phoneOnly != null) ...[
            const SizedBox(height: AppSizes.smallGap),
            TileGrid(
              children: [
                if (audio != null)
                  Tile(
                    icon: 'headphones',
                    text: 'Звук',
                    label: 'Звук на телефон',
                    on: state.soundFrom(pc),
                    onPressed: () => actions.setSoundOnPhone(state, pc, !state.soundFrom(pc)),
                  ),
                if (phoneOnly != null)
                  Tile(
                    icon: 'speaker-slash',
                    text: 'Тихо на ПК',
                    label: 'Только на телефоне',
                    on: phoneOnly,
                    onPressed: () => actions.set(state, pc, SettingKey.phoneOnly, !phoneOnly),
                  ),
              ],
            ),
          ],
          if (media != null) ...[const SizedBox(height: 10), DeviceMedia(state: state, media: media, actions: actions)],
        ],
      ],
    );
  }
}
