/// The service state of docs/UI-CONTRACT.md as immutable Dart types.
library;

import 'json.dart';

enum DeviceKind { pc, phone }

enum DeviceOs { linux, windows, android }

enum LinkState { connected, connecting, offline, dormant }

enum LinkPath { lan, tailscale, direct, relay }

enum PcAudioState { off, idle, playing, blocked }

enum MicState { off, waiting, live, blocked }

enum MicBlock {
  phoneApp('phone_app'),
  permission('permission'),
  noCable('no_cable'),
  offline('offline');

  const MicBlock(this.wire);
  final String wire;
}

enum SetupStep { notifications, microphone, battery, autostart }

/// What two or three headphone taps do; [wire] is the persisted `TapAction.pref` of the Android app.
enum TapAction {
  playPause('play_pause'),
  next('next'),
  previous('previous'),
  volumeUp('volume_up'),
  volumeDown('volume_down'),
  nothing('none');

  const TapAction(this.wire);
  final String wire;
}

final _tapActions = {for (final a in TapAction.values) a.wire: a};
final _micBlocks = {for (final b in MicBlock.values) b.wire: b};

class UiState {
  UiState._(this._raw, JsonObject o)
    : service = o.get<bool>('service'),
      self = Device._(o.object('self')),
      peers = o.list('peers', (v, path) => Device._(JsonObject(v, path))),
      pcAudio = PcAudioStream._(o.object('streams').object('pcAudio')),
      mic = MicStream._(o.object('streams').object('mic')),
      media = o.maybeObject('media')?.let(Media._),
      setup = o.list('setup', (v, path) => JsonObject.parseChoice(v, path, SetupStep.values.asNameMap()));

  factory UiState.fromJson(Map<String, Object?> json) => UiState._(json, JsonObject(json, 'state'));

  final Map<String, Object?> _raw;

  /// The global switch: false = the user turned AudioBridge off on this device.
  final bool service;
  final Device self;
  final List<Device> peers;
  final PcAudioStream pcAudio;
  final MicStream mic;
  final Media? media;

  /// Phone only: steps still missing.
  final List<SetupStep> setup;

  Device? device(String id) => self.id == id ? self : peers.where((d) => d.id == id).firstOrNull;

  /// Nothing but the stream levels differs.
  bool sameExceptLevels(UiState other) => sameJsonIgnoringLevels(_raw, other._raw);
}

class Device {
  Device._(JsonObject o)
    : id = o.get<String>('id'),
      name = o.get<String>('name'),
      kind = o.choice('kind', DeviceKind.values.asNameMap()),
      os = o.maybeChoice('os', DeviceOs.values.asNameMap()),
      app = o.maybe<String>('app'),
      link = o.maybeObject('link')?.let(DeviceLink._),
      caps = o.strings('caps').toSet(),
      settings = Settings._(o.object('settings'));

  final String id;
  final String name;
  final DeviceKind kind;

  /// Null while unknown (an older peer).
  final DeviceOs? os;

  /// App version; null while unknown.
  final String? app;

  /// Null for the device this UI runs on.
  final DeviceLink? link;

  /// Setting keys that can be changed right now.
  final Set<String> caps;
  final Settings settings;

  bool get connected => link == null || link!.state == LinkState.connected;
}

class DeviceLink {
  DeviceLink._(JsonObject o)
    : state = o.choice('state', LinkState.values.asNameMap()),
      path = o.maybeChoice('path', LinkPath.values.asNameMap()),
      pingMs = o.maybeInt('pingMs'),
      bufferMs = o.maybeInt('bufferMs'),
      kbps = o.maybeInt('kbps');

  final LinkState state;
  final LinkPath? path;
  final int? pingMs;
  final int? bufferMs;
  final int? kbps;
}

/// Settings of a PC or a phone; null = the owner has not reported that key.
class Settings {
  Settings._(JsonObject o)
    : audio = o.maybe<bool>('audio'),
      mic = o.maybe<bool>('mic'),
      micDefault = o.maybe<bool>('micDefault'),
      micReady = o.maybe<bool>('micReady'),
      volume = o.maybeInt('volume'),
      muted = o.maybe<bool>('muted'),
      mutedPcs = o.has('mutedPcs') ? o.strings('mutedPcs').toSet() : null,
      phoneOnly = o.maybe<bool>('phoneOnly'),
      autostart = o.maybe<bool>('autostart'),
      headset = o.maybeObject('headset')?.let(Headset._);

  final bool? audio;
  final bool? mic;
  final bool? micDefault;
  final bool? micReady;
  final int? volume;
  final bool? muted;

  /// The phone's own settings only: PCs whose sound is muted on it. A PC sees its own entry as [muted].
  final Set<String>? mutedPcs;
  final bool? phoneOnly;
  final bool? autostart;
  final Headset? headset;
}

/// Headphone buttons on the phone. Always sent as a whole object.
class Headset {
  const Headset({
    required this.enabled,
    required this.single,
    required this.doubleTap,
    required this.tripleTap,
    required this.target,
  });

  Headset._(JsonObject o)
    : enabled = o.get<bool>('enabled'),
      single = o.get<bool>('single'),
      doubleTap = o.choice('double', _tapActions),
      tripleTap = o.choice('triple', _tapActions),
      target = o.maybe<String>('target');

  final bool enabled;
  final bool single;
  final TapAction doubleTap;
  final TapAction tripleTap;

  /// The PC the buttons control; null = automatic.
  final String? target;

  Headset copyWith({bool? enabled, bool? single, TapAction? doubleTap, TapAction? tripleTap}) => Headset(
    enabled: enabled ?? this.enabled,
    single: single ?? this.single,
    doubleTap: doubleTap ?? this.doubleTap,
    tripleTap: tripleTap ?? this.tripleTap,
    target: target,
  );

  Headset withTarget(String? target) =>
      Headset(enabled: enabled, single: single, doubleTap: doubleTap, tripleTap: tripleTap, target: target);

  Map<String, Object?> toJson() => {
    'enabled': enabled,
    'single': single,
    'double': doubleTap.wire,
    'triple': tripleTap.wire,
    'target': target,
  };
}

class PcAudioStream {
  PcAudioStream._(JsonObject o)
    : state = o.choice('state', PcAudioState.values.asNameMap()),
      level = o.get<num>('level').toDouble();

  final PcAudioState state;

  /// 0.0–1.0.
  final double level;
}

class MicStream {
  MicStream._(JsonObject o)
    : state = o.choice('state', MicState.values.asNameMap()),
      reason = o.maybeChoice('reason', _micBlocks),
      usedBy = o.strings('usedBy');

  final MicState state;
  final MicBlock? reason;

  /// Programs on the PC that record the phone mic.
  final List<String> usedBy;
}

class Media {
  Media._(JsonObject o)
    : playing = o.get<bool>('playing'),
      app = o.get<String>('app'),
      title = o.get<String>('title'),
      artist = o.get<String>('artist'),
      peer = o.get<String>('peer');

  final bool playing;
  final String app;
  final String title;
  final String artist;

  /// The PC that plays.
  final String peer;
}

extension<T extends Object> on T {
  R let<R>(R Function(T) f) => f(this);
}
