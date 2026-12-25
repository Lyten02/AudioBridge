/// Controls used by both the PC window and the phone: the volume of a device, its on/off settings, the media keys.
library;

import 'package:material_ui/material_ui.dart';

import '../contract/command.dart';
import '../contract/state.dart';
import 'actions.dart';
import 'controls.dart';
import 'labels.dart';
import 'media_row.dart';
import 'sheet.dart';
import 'volume_bar.dart';

/// The volume bar of [device]; nothing when it does not let its volume be changed.
class DeviceVolume extends StatelessWidget {
  const DeviceVolume({
    required this.state,
    required this.device,
    required this.actions,
    required this.icon,
    this.label = 'Громкость',
    super.key,
  });

  final UiState state;
  final Device device;
  final UiActions actions;
  final String icon;
  final String label;

  @override
  Widget build(BuildContext context) {
    final settings = device.settings;
    final volume = device.shown(SettingKey.volume, settings.volume);
    if (volume == null) return const SizedBox();
    final muted = device.shown(SettingKey.muted, settings.muted);
    final mutesPcs = device.caps.contains(SettingKey.mutedPcs) && state.peers.isNotEmpty;
    return VolumeBar(
      icon: icon,
      label: label,
      value: volume,
      muted: muted ?? (mutesPcs && state.allPcsMuted),
      onChanged: (v) => actions.set(state, device, SettingKey.volume, v),
      onMute: muted != null
          ? (on) => actions.set(state, device, SettingKey.muted, on)
          : mutesPcs
          ? (on) => actions.muteAllPcs(state, on)
          : null,
    );
  }
}

/// The switches of a PC, in the window of that PC and in its sheet on the phone.
class PcSwitches extends StatelessWidget {
  const PcSwitches({required this.state, required this.pc, required this.actions, super.key});

  final UiState state;
  final Device pc;
  final UiActions actions;

  @override
  Widget build(BuildContext context) {
    final onPhone = state.self.kind == DeviceKind.phone;
    final settings = pc.settings;
    final audio = pc.shown(SettingKey.audio, settings.audio);
    Widget? row(String key, bool? value, String label, String icon) => switch (pc.shown(key, value)) {
      final value? => SwitchRow(
        label: label,
        icon: onPhone ? icon : null,
        value: value,
        onChanged: (on) => actions.set(state, pc, key, on),
      ),
      null => null,
    };
    return Column(
      mainAxisSize: MainAxisSize.min,
      children: [
        if (audio != null)
          SwitchRow(
            label: 'Звук на телефон',
            icon: onPhone ? 'headphones' : null,
            note: !onPhone && state.pcAudio.state == PcAudioState.blocked ? 'Нет доступа к звуку' : null,
            value: onPhone ? state.soundFrom(pc) : audio,
            onChanged: (on) =>
                onPhone ? actions.setSoundOnPhone(state, pc, on) : actions.set(state, pc, SettingKey.audio, on),
          ),
        ?row(SettingKey.phoneOnly, settings.phoneOnly, 'Только на телефоне', 'speaker-slash'),
        // In the PC window one switch, beside the phone, stands for both ends (UiActions.setMicOnPc).
        if (onPhone) ?row(SettingKey.mic, settings.mic, 'Принимать микрофон', 'microphone'),
        ?row(SettingKey.micDefault, settings.micDefault, 'Основной микрофон', 'star'),
        ?row(SettingKey.autostart, settings.autostart, 'Автозапуск', 'rocket-launch'),
      ],
    );
  }
}

/// The buttons of the headset connected to [phone].
class HeadsetControls extends StatelessWidget {
  const HeadsetControls({
    required this.state,
    required this.phone,
    required this.headset,
    required this.actions,
    super.key,
  });

  final UiState state;
  final Device phone;
  final Headset headset;
  final UiActions actions;

  void _set(Headset value) => actions.set(state, phone, SettingKey.headset, value);

  @override
  Widget build(BuildContext context) {
    final onPhone = state.self.kind == DeviceKind.phone;
    final taps = [for (final action in TapAction.values) Choice(action, action.label)];
    final details = Column(
      mainAxisSize: MainAxisSize.min,
      children: [
        SwitchRow(
          label: 'Один наушник',
          value: headset.single,
          onChanged: (on) => _set(headset.copyWith(single: on)),
        ),
        if (headset.single) ...[
          ChoiceRow(
            label: '2 касания',
            value: headset.doubleTap,
            choices: taps,
            menu: !onPhone,
            onChanged: (action) => _set(headset.copyWith(doubleTap: action)),
          ),
          ChoiceRow(
            label: '3 касания',
            value: headset.tripleTap,
            choices: taps,
            menu: !onPhone,
            onChanged: (action) => _set(headset.copyWith(tripleTap: action)),
          ),
        ],
        // Only the phone knows all its PCs.
        if (onPhone)
          ChoiceRow<String?>(
            label: 'Какой компьютер',
            value: headset.target,
            choices: [const Choice(null, 'Автоматически'), for (final pc in state.peers) Choice(pc.id, pc.name)],
            menu: false,
            onChanged: (id) => _set(headset.withTarget(id)),
          ),
      ],
    );
    return Column(
      mainAxisSize: MainAxisSize.min,
      children: [
        SwitchRow(
          label: 'Кнопки наушников',
          value: headset.enabled,
          onChanged: (on) => _set(headset.copyWith(enabled: on)),
        ),
        headset.enabled
            ? details
            : ExcludeFocus(
                child: IgnorePointer(child: Opacity(opacity: .4, child: details)),
              ),
      ],
    );
  }
}

/// [MediaRow] wired to the PC that plays.
class DeviceMedia extends StatelessWidget {
  const DeviceMedia({required this.state, required this.media, required this.actions, super.key});

  final UiState state;
  final Media media;
  final UiActions actions;

  @override
  Widget build(BuildContext context) => MediaRow(
    media,
    onAction: (action) => actions.send(Command.media(media.peer == state.self.id ? selfTarget : media.peer, action)),
  );
}
