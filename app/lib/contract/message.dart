/// Messages from the service.
library;

import 'dart:convert';

import 'json.dart';
import 'state.dart';

/// The contract version this UI speaks (`hello.api`).
const contractApi = 1;

sealed class ServiceMessage {
  const ServiceMessage();

  /// Parses one JSON object. Throws [ContractException] on malformed input, without quoting it: a pairing answer
  /// holds a secret.
  static ServiceMessage parse(String line) {
    final Object? json;
    try {
      json = jsonDecode(line);
    } on FormatException {
      throw const ContractException('message', 'not JSON');
    }
    final o = JsonObject(json, 'message');
    return switch (o.get<String>('type')) {
      'hello' => HelloMessage(api: o.get<int>('api'), app: o.get<String>('app'), self: o.get<String>('self')),
      'state' => StateMessage(UiState.fromJson(json! as Map<String, Object?>)),
      'ok' => OkMessage(o.get<String>('re')),
      'error' => ErrorMessage(
        re: o.maybe<String>('re'),
        code: o.get<String>('code'),
        message: o.maybe<String>('message') ?? '',
      ),
      'pairing' => PairingMessage(re: o.get<String>('re'), uri: o.get<String>('uri')),
      final type => UnknownMessage(type),
    };
  }
}

class HelloMessage extends ServiceMessage {
  const HelloMessage({required this.api, required this.app, required this.self});

  final int api;
  final String app;
  final String self;
}

class StateMessage extends ServiceMessage {
  const StateMessage(this.state);

  final UiState state;
}

class OkMessage extends ServiceMessage {
  const OkMessage(this.re);

  final String re;
}

class ErrorMessage extends ServiceMessage {
  const ErrorMessage({required this.re, required this.code, required this.message});

  final String? re;

  /// offline | unsupported | invalid | failed.
  final String code;
  final String message;
}

/// Answer to [Command.pairing]. [uri] is a secret: never log it.
class PairingMessage extends ServiceMessage {
  const PairingMessage({required this.re, required this.uri});

  final String re;
  final String uri;
}

/// A message type added by a newer service.
class UnknownMessage extends ServiceMessage {
  const UnknownMessage(this.type);

  final String type;
}
