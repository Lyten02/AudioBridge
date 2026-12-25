/// Contract messages over the platform channels of the Android app (UiChannel.kt).
library;

import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

import 'service_link.dart';

class AndroidLink implements ServiceLink {
  static const _commands = MethodChannel('audiobridge/ui');
  static const _messages = EventChannel('audiobridge/ui/state');

  late final _events = StreamController<LinkEvent>(onListen: _open);
  StreamSubscription<Object?>? _subscription;

  @override
  Stream<LinkEvent> get events => _events.stream;

  void _open() {
    _events.add(const LinkUp());
    _subscription = _messages.receiveBroadcastStream().listen(
      (message) => _events.add(LinkLine(message! as String)),
      onError: (Object e) {
        debugPrint('level=error component=android-link phase=listen reason="$e"');
        _events.add(const LinkDown());
      },
    );
  }

  @override
  void send(String json) => unawaited(_send(json));

  Future<void> _send(String json) async {
    try {
      await _commands.invokeMethod<void>('send', json);
    } on PlatformException catch (e) {
      debugPrint('level=error component=android-link phase=send code=${e.code}');
    }
  }

  @override
  Future<void> close() async {
    await _subscription?.cancel();
    unawaited(_events.close());
  }
}
