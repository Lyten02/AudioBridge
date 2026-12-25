/// Shows the pairing code when asked from outside the window: `audiobridge-ui --pair` (the Omarchy panel).
library;

import 'dart:async';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../contract/state.dart';
import '../control/bridge_controller.dart';
import 'pairing.dart';

class PairingRequests extends StatefulWidget {
  const PairingRequests(this.controller, {required this.child, this.atStart = false, super.key});

  /// `pair`: a second `audiobridge-ui --pair` while this window runs (linux/runner/my_application.cc).
  static const channel = MethodChannel('audiobridge/window');

  final BridgeController controller;
  final bool atStart;
  final Widget child;

  @override
  State<PairingRequests> createState() => _PairingRequestsState();
}

class _PairingRequestsState extends State<PairingRequests> {
  late bool _asked = widget.atStart;
  bool _open = false;

  @override
  void initState() {
    super.initState();
    widget.controller.addListener(_answer);
    PairingRequests.channel.setMethodCallHandler((call) async {
      if (call.method != 'pair') throw MissingPluginException(call.method);
      _asked = true;
      _answer();
    });
  }

  @override
  void dispose() {
    PairingRequests.channel.setMethodCallHandler(null);
    widget.controller.removeListener(_answer);
    super.dispose();
  }

  /// Waits for the first state. Without a phone the window itself already shows the code.
  void _answer() {
    final state = widget.controller.state;
    if (!_asked || state == null) return;
    _asked = false;
    if (_open || !state.service || state.self.kind != DeviceKind.pc || state.peers.isEmpty) return;
    _open = true;
    unawaited(showPairing(context, widget.controller).whenComplete(() => _open = false));
  }

  @override
  Widget build(BuildContext context) => widget.child;
}
