/// The value behind a slider: follows the service, except while the user drags it and until the service confirms the
/// result (at most [_confirmTimeout]). Sends at most one command per [_sendInterval], always including the last value.
library;

import 'dart:async';

import 'package:flutter/foundation.dart';

class DragValue extends ChangeNotifier implements ValueListenable<int> {
  DragValue(this._remote, this._send);

  static const _sendInterval = Duration(milliseconds: 50);
  static const _confirmTimeout = Duration(seconds: 1);

  final void Function(int value) _send;

  int _remote;

  /// The user's value; null = follow the service.
  int? _local;
  bool _dragging = false;
  int? _lastSent;
  int? _unsent;
  Timer? _throttle;
  Timer? _confirm;

  @override
  int get value => _local ?? _remote;

  /// The service reported [value].
  void remote(int value) {
    if (value == _remote) return;
    final shown = this.value;
    _remote = value;
    if (!_dragging && _local == value) _release();
    if (this.value != shown) notifyListeners();
  }

  void drag(int value) {
    if (!_dragging) {
      _dragging = true;
      _lastSent = null;
      _confirm?.cancel();
    }
    if (value == this.value) return;
    _local = value;
    _offer(value);
    notifyListeners();
  }

  void dragEnd(int value) {
    drag(value);
    _dragging = false;
    if (_local == null || _local == _remote) {
      _release();
    } else {
      _confirm = Timer(_confirmTimeout, () {
        _release();
        notifyListeners();
      });
    }
  }

  void _offer(int value) {
    if (_throttle != null) {
      _unsent = value;
      return;
    }
    _unsent = null;
    if (value == _lastSent) return;
    _lastSent = value;
    _send(value);
    _throttle = Timer(_sendInterval, () {
      _throttle = null;
      if (_unsent case final waiting?) _offer(waiting);
    });
  }

  void _release() {
    _confirm?.cancel();
    _local = null;
  }

  @override
  void dispose() {
    // The last value must reach the service even if the slider disappears right after the drag.
    _throttle?.cancel();
    if (_unsent case final waiting? when waiting != _lastSent) _send(waiting);
    _confirm?.cancel();
    super.dispose();
  }
}
