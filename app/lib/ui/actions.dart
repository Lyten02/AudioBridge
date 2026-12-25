/// What the controls do: commands to the service, with a short message when one is refused.
///
/// Some controls stand for two settings at once; the rules for that are here, not in the widgets.
library;

import 'package:material_ui/material_ui.dart';

import '../contract/command.dart';
import '../contract/state.dart';
import '../control/bridge_controller.dart';
import 'labels.dart';

/// The outer [ScaffoldMessenger], so messages also show above open sheets.
final messengerKey = GlobalKey<ScaffoldMessengerState>();

class UiActions {
  const UiActions(this.controller);

  final BridgeController controller;

  Future<void> send(Command command) async {
    try {
      await controller.send(command);
    } on CommandFailure catch (e) {
      report(e);
    }
  }

  void report(CommandFailure failure) => messengerKey.currentState
    ?..hideCurrentSnackBar()
    ..showSnackBar(SnackBar(content: Text(failure.label)));

  void set(UiState state, Device device, String key, Object value) =>
      send(Command.set(device.id == state.self.id ? selfTarget : device.id, key, value));

  /// The microphone switch of the PC window: the phone gives its microphone and this PC takes it.
  void setMicOnPc(UiState state, Device phone, bool on) {
    if (on && state.self.settings.mic == false && state.self.caps.contains(SettingKey.mic)) {
      set(state, state.self, SettingKey.mic, true);
    }
    if (phone.settings.mic != on) set(state, phone, SettingKey.mic, on);
  }

  /// The sound switch of a PC on the phone: the PC sends it and this phone plays it.
  void setSoundOnPhone(UiState state, Device pc, bool on) {
    if (on && state.mutesOnly(pc)) {
      final others = {...state.mutedPcs}..remove(pc.id);
      set(state, state.self, SettingKey.mutedPcs, others);
    }
    if (pc.settings.audio != on) set(state, pc, SettingKey.audio, on);
  }

  /// The icon in the phone's volume bar: every PC at once.
  void muteAllPcs(UiState state, bool muted) => set(state, state.self, SettingKey.mutedPcs, {
    if (muted)
      for (final pc in state.peers) pc.id,
  });
}

extension SharedSettings on UiState {
  Set<String> get mutedPcs => self.settings.mutedPcs ?? const {};

  bool get allPcsMuted => peers.isNotEmpty && peers.every((pc) => mutedPcs.contains(pc.id));

  /// [pc] is muted on this phone while others are not: then its own switch shows it, not the volume bar.
  bool mutesOnly(Device pc) => !allPcsMuted && mutedPcs.contains(pc.id);

  bool soundFrom(Device pc) => pc.settings.audio == true && !mutesOnly(pc);
}

extension Supported on Device {
  /// The value to show, or null when the control must not be on screen.
  T? shown<T>(String key, T? value) => caps.contains(key) ? value : null;
}
