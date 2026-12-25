/// Temporary screen on stock Material widgets: shows the whole state and changes every setting. The approved design
/// replaces lib/screen; contract, link and control stay.
library;

import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../contract/command.dart';
import '../contract/state.dart';
import '../control/bridge_controller.dart';
import 'controls.dart';
import 'device_card.dart';
import 'labels.dart';

class HomeScreen extends StatelessWidget {
  const HomeScreen(this.controller, {super.key});

  final BridgeController controller;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: controller,
    builder: (context, _) {
      final state = controller.state;
      return Scaffold(
        appBar: AppBar(
          title: const Text('AudioBridge'),
          actions: [
            if (state != null)
              Switch(
                value: state.service,
                onChanged: (on) => _send(context, Command.service(on: on)),
              ),
            const SizedBox(width: 12),
          ],
        ),
        body: state == null
            ? Center(child: Text(controller.status.label, textAlign: TextAlign.center))
            : SafeArea(top: false, child: _body(context, state)),
      );
    },
  );

  Widget _body(BuildContext context, UiState state) {
    final onPhone = state.self.kind == DeviceKind.phone;
    final pcs = [state.self, ...state.peers].where((d) => d.kind == DeviceKind.pc).toList();
    final mutedPcs = state.self.caps.contains(SettingKey.mutedPcs) ? state.self.settings.mutedPcs : null;
    return ListView(
      padding: const EdgeInsets.all(12),
      children: [
        if (!state.service) const Card(child: ListTile(title: Text('AudioBridge выключен на этом устройстве'))),
        for (final step in state.setup)
          Card(
            child: ListTile(
              leading: const PhosphorIcon('warning'),
              title: Text(step.label),
              onTap: () => _send(context, Command.setup(step)),
            ),
          ),
        _streams(state),
        if (state.media case final media?) _media(context, state, media),
        DeviceCard(
          device: state.self,
          pcs: pcs,
          onSet: (key, value) => _send(context, Command.set(selfTarget, key, value)),
        ),
        for (final peer in state.peers)
          DeviceCard(
            key: ValueKey(peer.id),
            device: peer,
            pcs: pcs,
            onSet: (key, value) => _send(context, Command.set(peer.id, key, value)),
            mutedHere: mutedPcs?.contains(peer.id),
            onMuteHere: (muted) => _send(
              context,
              Command.set(
                selfTarget,
                SettingKey.mutedPcs,
                muted ? {...?mutedPcs, peer.id} : {...?mutedPcs?.where((id) => id != peer.id)},
              ),
            ),
            onUnpair: onPhone ? () => _unpair(context, peer) : null,
          ),
        const SizedBox(height: 8),
        Wrap(
          spacing: 8,
          runSpacing: 8,
          children: onPhone
              ? [
                  _button('qr-code', 'Добавить компьютер', () => _send(context, const Command.scan())),
                  _button('arrow-clockwise', 'Искать сейчас', () => _send(context, const Command.wake())),
                ]
              : [
                  _button('qr-code', 'Подключить телефон', () => _showPairing(context)),
                  _button('power', 'Закрыть AudioBridge', () => _send(context, const Command.quit())),
                ],
        ),
      ],
    );
  }

  Widget _streams(UiState state) => Card(
    child: Column(
      children: [
        ListTile(
          leading: PhosphorIcon(state.pcAudio.state == PcAudioState.off ? 'speaker-slash' : 'speaker-high'),
          title: const Text('Звук ПК → телефон'),
          subtitle: Text(state.pcAudio.state.label),
        ),
        ValueListenableBuilder(
          valueListenable: controller.pcAudioLevel,
          builder: (_, level, _) => LinearProgressIndicator(value: level.clamp(0, 1)),
        ),
        ListTile(
          leading: PhosphorIcon(state.mic.state == MicState.off ? 'microphone-slash' : 'microphone'),
          title: const Text('Микрофон телефона → ПК'),
          subtitle: Text(state.mic.label),
        ),
      ],
    ),
  );

  Widget _media(BuildContext context, UiState state, Media media) {
    final target = media.peer == state.self.id ? selfTarget : media.peer;
    Widget control(String icon, String tooltip, MediaAction action) => IconButton(
      tooltip: tooltip,
      icon: PhosphorIcon(icon),
      onPressed: () => _send(context, Command.media(target, action)),
    );
    final about = [media.artist, media.app, state.device(media.peer)?.name ?? ''].where((s) => s.isNotEmpty);
    return Card(
      child: ListTile(
        title: Text(media.title.isEmpty ? 'Без названия' : media.title),
        subtitle: Text(about.join(' · ')),
        trailing: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            control('skip-back', 'Предыдущий', MediaAction.previous),
            control(
              media.playing ? 'pause-fill' : 'play-fill',
              media.playing ? 'Пауза' : 'Играть',
              MediaAction.playPause,
            ),
            control('skip-forward', 'Следующий', MediaAction.next),
          ],
        ),
      ),
    );
  }

  Widget _button(String icon, String label, VoidCallback onPressed) =>
      FilledButton.tonalIcon(onPressed: onPressed, icon: PhosphorIcon(icon, size: 20), label: Text(label));

  Future<void> _send(BuildContext context, Command command) async {
    final messenger = ScaffoldMessenger.of(context);
    try {
      await controller.send(command);
    } on CommandFailure catch (e) {
      messenger
        ..hideCurrentSnackBar()
        ..showSnackBar(SnackBar(content: Text(e.label)));
    }
  }

  Future<void> _unpair(BuildContext context, Device pc) async {
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        title: Text('Удалить ${pc.name}?'),
        content: const Text('Чтобы вернуть компьютер, снова отсканируйте QR-код.'),
        actions: [
          TextButton(onPressed: () => Navigator.pop(context, false), child: const Text('Отмена')),
          TextButton(onPressed: () => Navigator.pop(context, true), child: const Text('Удалить')),
        ],
      ),
    );
    if (confirmed == true && context.mounted) await _send(context, Command.unpair(pc.id));
  }

  Future<void> _showPairing(BuildContext context) async {
    final messenger = ScaffoldMessenger.of(context);
    final String uri;
    try {
      uri = await controller.pairingUri();
    } on CommandFailure catch (e) {
      messenger.showSnackBar(SnackBar(content: Text(e.label)));
      return;
    }
    if (!context.mounted) return;
    unawaited(
      showDialog<void>(
        context: context,
        builder: (context) =>
            AlertDialog(title: const Text('Отсканируйте в AudioBridge на телефоне'), content: QrView(uri)),
      ),
    );
  }
}
