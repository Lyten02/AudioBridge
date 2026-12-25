/// Every setting of one device. The same card serves this device and a peer; only the keys that can be changed
/// right now (`caps`) are shown.
library;

import 'package:material_ui/material_ui.dart';

import '../contract/command.dart';
import '../contract/state.dart';
import 'controls.dart';
import 'labels.dart';

class DeviceCard extends StatelessWidget {
  const DeviceCard({
    super.key,
    required this.device,
    required this.pcs,
    required this.onSet,
    this.mutedHere,
    this.onMuteHere,
    this.onUnpair,
  });

  final Device device;

  /// PCs the phone's headphone buttons can control.
  final List<Device> pcs;
  final void Function(String key, Object value) onSet;

  /// On the phone, for a PC: its sound is muted on this phone.
  final bool? mutedHere;
  final ValueChanged<bool>? onMuteHere;
  final VoidCallback? onUnpair;

  bool _shown(String key) => device.caps.contains(key);

  Widget _switch(String key, String title, bool? value, {String? subtitle}) {
    if (value == null || !_shown(key)) return const SizedBox.shrink();
    return SwitchListTile(
      title: Text(title),
      subtitle: subtitle == null ? null : Text(subtitle),
      value: value,
      onChanged: (on) => onSet(key, on),
    );
  }

  @override
  Widget build(BuildContext context) {
    final s = device.settings;
    final phone = device.kind == DeviceKind.phone;
    final link = device.link;
    final details = [
      ?device.os?.name,
      ?device.app,
      if (link?.pingMs case final ms?) 'пинг $ms мс',
      if (link?.bufferMs case final ms?) 'буфер $ms мс',
      if (link?.kbps case final kbps?) '$kbps кбит/с',
    ];
    return Card(
      child: Column(
        children: [
          ListTile(
            leading: PhosphorIcon(phone ? 'device-mobile' : 'desktop'),
            title: Text(device.name),
            subtitle: Text('${link?.label ?? 'Это устройство'}\n${details.join(' · ')}'),
            isThreeLine: true,
            trailing: onUnpair == null
                ? null
                : IconButton(tooltip: 'Удалить', onPressed: onUnpair, icon: const PhosphorIcon('trash')),
          ),
          if (mutedHere case final muted?)
            SwitchListTile(title: const Text('Без звука на этом телефоне'), value: muted, onChanged: onMuteHere),
          _switch(SettingKey.audio, 'Звук ПК на телефон', s.audio),
          _switch(SettingKey.phoneOnly, 'Только на телефоне', s.phoneOnly),
          _switch(
            SettingKey.mic,
            phone ? 'Микрофон телефона' : 'Принимать микрофон телефона',
            s.mic,
            subtitle: s.micReady == false ? 'Не готов: откройте AudioBridge на телефоне' : null,
          ),
          _switch(SettingKey.micDefault, 'Основной микрофон ПК', s.micDefault),
          _switch(SettingKey.muted, phone ? 'Без звука этого ПК на телефоне' : 'Без звука', s.muted),
          if (s.volume case final volume? when _shown(SettingKey.volume))
            ListTile(
              title: Text(phone ? 'Громкость телефона' : 'Громкость ПК'),
              subtitle: LevelSlider(value: volume, onSend: (v) => onSet(SettingKey.volume, v)),
            ),
          _switch(SettingKey.autostart, 'Запускать при входе в систему', s.autostart),
          if (s.headset case final headset? when _shown(SettingKey.headset))
            _HeadsetSettings(headset: headset, pcs: pcs, onChanged: (h) => onSet(SettingKey.headset, h)),
        ],
      ),
    );
  }
}

class _HeadsetSettings extends StatelessWidget {
  const _HeadsetSettings({required this.headset, required this.pcs, required this.onChanged});

  final Headset headset;
  final List<Device> pcs;
  final ValueChanged<Headset> onChanged;

  Widget _tap(String title, TapAction value, ValueChanged<TapAction> onPick) => ListTile(
    title: Text(title),
    trailing: DropdownButton<TapAction>(
      value: value,
      onChanged: (a) => a == null ? null : onPick(a),
      items: [for (final a in TapAction.values) DropdownMenuItem(value: a, child: Text(a.label))],
    ),
  );

  @override
  Widget build(BuildContext context) {
    // A target that is not in the list (unpaired, or another PC seen from this PC) still has to be selectable.
    final targets = {
      null: 'Авто',
      for (final pc in pcs) pc.id: pc.name,
      if (headset.target case final id? when pcs.every((pc) => pc.id != id)) id: 'Другой ПК',
    };
    return Column(
      children: [
        SwitchListTile(
          title: const Text('Кнопки наушников управляют ПК'),
          value: headset.enabled,
          onChanged: (on) => onChanged(headset.copyWith(enabled: on)),
        ),
        if (headset.enabled) ...[
          ListTile(
            title: const Text('Какой компьютер'),
            trailing: DropdownButton<String?>(
              value: headset.target,
              onChanged: (id) => onChanged(headset.withTarget(id)),
              items: [
                for (final MapEntry(key: id, value: name) in targets.entries)
                  DropdownMenuItem(value: id, child: Text(name)),
              ],
            ),
          ),
          SwitchListTile(
            title: const Text('Один наушник'),
            subtitle: const Text('Одинаковые действия на левом и правом'),
            value: headset.single,
            onChanged: (on) => onChanged(headset.copyWith(single: on)),
          ),
          if (headset.single) ...[
            _tap('2 касания', headset.doubleTap, (a) => onChanged(headset.copyWith(doubleTap: a))),
            _tap('3 касания', headset.tripleTap, (a) => onChanged(headset.copyWith(tripleTap: a))),
          ],
        ],
      ],
    );
  }
}
