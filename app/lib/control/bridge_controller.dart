/// The UI's view of the service: connection status, the last state, and commands with their answers.
///
/// Invariant: a setting shown on screen comes from [state] only; commands never edit it locally. Sliders hold their
/// own value while they are dragged (drag_value.dart).
library;

import 'dart:async';

import 'package:flutter/foundation.dart';

import '../contract/command.dart';
import '../contract/json.dart';
import '../contract/message.dart';
import '../contract/state.dart';
import '../link/service_link.dart';

enum ServiceStatus {
  connecting,

  /// The service is not running; the link keeps trying.
  offline,
  ready,

  /// The service speaks another contract version or sends broken state.
  incompatible,
}

/// Why a command was refused: a contract error code, or `offline`/`timeout` found on this side.
class CommandFailure implements Exception {
  const CommandFailure(this.code, [this.message = '']);

  final String code;
  final String message;

  @override
  String toString() => 'CommandFailure($code): $message';
}

class BridgeController extends ChangeNotifier {
  BridgeController(this._link) {
    _subscription = _link.events.listen(_onEvent);
  }

  static const _answerTimeout = Duration(seconds: 5);

  final ServiceLink _link;
  late final StreamSubscription<LinkEvent> _subscription;
  final _pending = <String, Completer<ServiceMessage>>{};
  int _nextId = 1;
  bool _disposed = false;

  /// `hello` announced another contract version: its states are not trusted until the next connection.
  bool _wrongApi = false;

  ServiceStatus _status = ServiceStatus.connecting;
  ServiceStatus get status => _status;

  /// The last state; null until the service has sent one and after it went away.
  UiState? _state;
  UiState? get state => _state;

  /// Level of the PC sound, 0.0–1.0; changes up to 20 times per second without notifying [BridgeController] itself.
  ValueListenable<double> get pcAudioLevel => _pcAudioLevel;
  final _pcAudioLevel = ValueNotifier<double>(0);

  void _onEvent(LinkEvent event) {
    switch (event) {
      case LinkUp():
        _wrongApi = false;
        _update(ServiceStatus.connecting, null);
      case LinkDown():
        _failPending();
        _update(ServiceStatus.offline, null);
      case LinkLine(:final json):
        _onLine(json);
    }
  }

  void _onLine(String json) {
    final ServiceMessage message;
    try {
      message = ServiceMessage.parse(json);
    } on ContractException catch (e) {
      debugPrint('level=error component=controller phase=parse path=${e.path} reason="${e.problem}"');
      if (e.path.startsWith('state')) _update(ServiceStatus.incompatible, null);
      return;
    }
    switch (message) {
      case HelloMessage(:final api):
        _wrongApi = api != contractApi;
        if (_wrongApi) _update(ServiceStatus.incompatible, null);
      case StateMessage(:final state):
        if (!_wrongApi) _onState(state);
      case OkMessage(:final re) || PairingMessage(:final re):
        _pending.remove(re)?.complete(message);
      case ErrorMessage(:final re, :final code, message: final text):
        _pending.remove(re)?.completeError(CommandFailure(code, text));
      case UnknownMessage():
        break;
    }
  }

  void _onState(UiState next) {
    _pcAudioLevel.value = next.pcAudio.level;
    final previous = _state;
    _state = next;
    if (_status == ServiceStatus.ready && previous != null && next.sameExceptLevels(previous)) return;
    _status = ServiceStatus.ready;
    notifyListeners();
  }

  void _update(ServiceStatus status, UiState? state) {
    if (_status == status && _state == state) return;
    _status = status;
    _state = state;
    if (state == null) _pcAudioLevel.value = 0;
    notifyListeners();
  }

  /// Sends [command] and completes when the service accepted it. Throws [CommandFailure].
  Future<void> send(Command command) => _request(command);

  /// The PC's pairing URI for the QR code. A secret: show it, never log or store it.
  Future<String> pairingUri() async => switch (await _request(const Command.pairing())) {
    PairingMessage(:final uri) => uri,
    _ => throw const CommandFailure('failed', 'unexpected answer to pairing'),
  };

  Future<ServiceMessage> _request(Command command) {
    if (_status != ServiceStatus.ready) return Future.error(const CommandFailure('offline'));
    final id = '${_nextId++}';
    final answer = _pending[id] = Completer<ServiceMessage>();
    _link.send(command.encode(id));
    return answer.future.timeout(
      _answerTimeout,
      onTimeout: () {
        _pending.remove(id);
        throw const CommandFailure('timeout');
      },
    );
  }

  void _failPending() {
    final waiting = [..._pending.values];
    _pending.clear();
    for (final answer in waiting) {
      answer.completeError(const CommandFailure('offline'));
    }
  }

  @override
  void dispose() {
    if (_disposed) return;
    _disposed = true;
    unawaited(_subscription.cancel());
    unawaited(_link.close());
    _failPending();
    _pcAudioLevel.dispose();
    super.dispose();
  }
}
