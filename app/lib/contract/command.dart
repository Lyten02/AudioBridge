/// Commands to the service.
library;

import 'dart:convert';

import 'state.dart';

/// `target` of a command for the device the UI runs on.
const selfTarget = 'self';

/// Keys of the `set` command and of `Device.caps`.
abstract final class SettingKey {
  static const audio = 'audio';
  static const mic = 'mic';
  static const micDefault = 'micDefault';
  static const volume = 'volume';
  static const muted = 'muted';
  static const mutedPcs = 'mutedPcs';
  static const phoneOnly = 'phoneOnly';
  static const autostart = 'autostart';
  static const headset = 'headset';
}

enum MediaAction { play, pause, playPause, next, previous }

class Command {
  const Command._(this.name, [this._fields = const {}]);

  /// Changes one setting of the device [target] (its id or [selfTarget]).
  Command.set(String target, String key, Object value)
    : this._('set', {'target': target, 'key': key, 'value': _wire(value)});

  static Object _wire(Object value) => switch (value) {
    Headset() => value.toJson(),
    Set<String>() => [...value],
    _ => value,
  };

  /// The global switch of this device.
  Command.service({required bool on}) : this._('service', {'on': on});

  /// Controls the player of the PC [target].
  Command.media(String target, MediaAction action) : this._('media', {'target': target, 'action': action.name});

  /// PC only: asks for the pairing URI.
  const Command.pairing() : this._('pairing');

  /// Phone only.
  Command.unpair(String target) : this._('unpair', {'target': target});

  /// Phone only: retry unreachable PCs now.
  const Command.wake() : this._('wake');

  /// Phone only: opens the system dialog of a setup step.
  Command.setup(SetupStep step) : this._('setup', {'step': step.name});

  /// Phone only: opens the QR scanner and pairs with the result.
  const Command.scan() : this._('scan');

  /// PC only: stops the service.
  const Command.quit() : this._('quit');

  final String name;
  final Map<String, Object?> _fields;

  String encode(String id) => jsonEncode({'id': id, 'cmd': name, ..._fields});
}
