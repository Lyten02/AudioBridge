/// JSON Lines over the service's unix socket. Phases: connect → open → down → (pause) → connect.
library;

import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/foundation.dart';

import 'service_link.dart';

class LinuxSocketLink implements ServiceLink {
  LinuxSocketLink(this.path);

  /// `$XDG_RUNTIME_DIR/audiobridge/ui.sock`.
  factory LinuxSocketLink.standard() {
    final runtime = Platform.environment['XDG_RUNTIME_DIR'];
    if (runtime == null || runtime.isEmpty) throw StateError('XDG_RUNTIME_DIR is not set');
    return LinuxSocketLink('$runtime/audiobridge/ui.sock');
  }

  static const _retryDelay = Duration(seconds: 1);

  final String path;

  late final _events = StreamController<LinkEvent>(onListen: () => unawaited(_run()));
  Socket? _socket;
  Timer? _retry;
  Completer<void>? _wakeUp;
  bool _closed = false;

  /// The last failure, to log a repeating one only once.
  String? _loggedFailure;

  @override
  Stream<LinkEvent> get events => _events.stream;

  Future<void> _run() async {
    while (!_closed) {
      try {
        final socket = await Socket.connect(InternetAddress(path, type: InternetAddressType.unix), 0);
        if (_closed) {
          socket.destroy();
          return;
        }
        _loggedFailure = null;
        await _serve(socket);
      } on SocketException catch (e) {
        _logFailure('connect', e.osError?.message ?? e.message);
      }
      if (_closed) return;
      _events.add(const LinkDown());
      await _pause();
    }
  }

  Future<void> _serve(Socket socket) async {
    _socket = socket;
    // Write errors surface here; the read side ends at the same time and drives the reconnect.
    unawaited(socket.done.then<void>((_) {}, onError: (Object _) {}));
    _events.add(const LinkUp());
    try {
      await for (final line in socket.cast<List<int>>().transform(utf8.decoder).transform(const LineSplitter())) {
        if (line.isNotEmpty && !_closed) _events.add(LinkLine(line));
      }
    } on SocketException catch (e) {
      _logFailure('read', e.osError?.message ?? e.message);
    } on FormatException {
      _logFailure('read', 'invalid UTF-8');
    } finally {
      _socket = null;
      socket.destroy();
    }
  }

  Future<void> _pause() {
    final wakeUp = _wakeUp = Completer<void>();
    _retry = Timer(_retryDelay, wakeUp.complete);
    return wakeUp.future;
  }

  void _logFailure(String phase, String reason) {
    final failure = 'component=socket-link phase=$phase reason="$reason"';
    if (failure == _loggedFailure) return;
    _loggedFailure = failure;
    debugPrint('level=warn $failure');
  }

  @override
  void send(String json) => _socket?.write('$json\n');

  @override
  Future<void> close() async {
    if (_closed) return;
    _closed = true;
    _retry?.cancel();
    if (_wakeUp case final wakeUp? when !wakeUp.isCompleted) wakeUp.complete();
    _socket?.destroy();
    unawaited(_events.close());
  }
}
