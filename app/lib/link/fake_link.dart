/// A stand-in service for design work and tests: starts from a state sample of docs/ui-contract and applies commands
/// to it the way the real owner of a setting would.
library;

import 'dart:async';
import 'dart:convert';
import 'dart:io';

import '../contract/command.dart';
import '../contract/state.dart';
import 'service_link.dart';

class FakeLink implements ServiceLink {
  FakeLink(String stateJson, {this.latency = const Duration(milliseconds: 60)})
    : _state = jsonDecode(stateJson) as Map<String, Object?>;

  /// [sample] is a file path, or the name of a sample in `docs/ui-contract` of the source tree this runs in.
  factory FakeLink.sample(String sample) => FakeLink(findSample(sample).readAsStringSync());

  static File findSample(String sample) {
    if (sample.contains('/') || sample.endsWith('.json')) return File(sample);
    for (final start in [Directory.current, File(Platform.resolvedExecutable).parent]) {
      for (var dir = start; ; dir = dir.parent) {
        final file = File('${dir.path}/docs/ui-contract/$sample.json');
        if (file.existsSync()) return file;
        if (dir.path == dir.parent.path) break;
      }
    }
    throw FileSystemException('no such sample in docs/ui-contract', sample);
  }

  final Duration latency;
  final Map<String, Object?> _state;
  final _timers = <Timer>{};

  /// Every command received, decoded.
  final commands = <Map<String, Object?>>[];

  late final _events = StreamController<LinkEvent>(onListen: _open);

  @override
  Stream<LinkEvent> get events => _events.stream;

  Map<String, Object?> get _self => _state['self']! as Map<String, Object?>;
  List<Map<String, Object?>> get _peers => (_state['peers']! as List<Object?>).cast();

  void _open() {
    _events.add(const LinkUp());
    _emit({'type': 'hello', 'api': 1, 'app': _self['app'] ?? 'fake', 'self': _self['kind']});
    _emit(_state);
  }

  void _emit(Map<String, Object?> message) => _events.add(LinkLine(jsonEncode(message)));

  @override
  void send(String json) {
    final command = jsonDecode(json) as Map<String, Object?>;
    commands.add(command);
    late final Timer timer;
    timer = Timer(latency, () {
      _timers.remove(timer);
      final error = _apply(command);
      final re = command['id'];
      if (error != null) {
        _emit({'type': 'error', 're': re, 'code': error, 'message': 'fake: $error'});
      } else if (command['cmd'] == 'pairing') {
        _emit({'type': 'pairing', 're': re, 'uri': 'audiobridge://pair?fake=1'});
      } else {
        _emit({'type': 'ok', 're': re});
        _emit(_state);
      }
    });
    _timers.add(timer);
  }

  /// Returns an error code, or null when accepted.
  String? _apply(Map<String, Object?> command) {
    switch (command['cmd']) {
      case 'set':
        return _set(command['target']! as String, command['key']! as String, command['value']);
      case 'service':
        _state['service'] = command['on'];
      case 'media':
        final media = _state['media'] as Map<String, Object?>?;
        if (media == null) return 'failed';
        media['playing'] = switch (MediaAction.values.byName(command['action']! as String)) {
          MediaAction.play => true,
          MediaAction.pause => false,
          MediaAction.playPause => !(media['playing']! as bool),
          MediaAction.next || MediaAction.previous => media['playing'],
        };
      case 'unpair':
        _state['peers'] = [..._peers.where((p) => p['id'] != command['target'])];
      case 'setup':
        _state['setup'] = [...(_state['setup'] as List<Object?>? ?? []).where((s) => s != command['step'])];
      case 'pairing' || 'wake' || 'scan' || 'quit':
        break;
      default:
        return 'unsupported';
    }
    return null;
  }

  String? _set(String target, String key, Object? value) {
    final device = target == 'self' || target == _self['id']
        ? _self
        : _peers.where((p) => p['id'] == target).firstOrNull;
    if (device == null) return 'invalid';
    final parsed = UiState.fromJson(_state).device(device['id']! as String)!;
    if (!parsed.connected) return 'offline';
    if (!parsed.caps.contains(key)) return 'unsupported';
    (device['settings']! as Map<String, Object?>)[key] = value;
    return null;
  }

  @override
  Future<void> close() async {
    for (final timer in _timers) {
      timer.cancel();
    }
    unawaited(_events.close());
  }
}
