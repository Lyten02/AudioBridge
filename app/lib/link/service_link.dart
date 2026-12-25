/// A two-way channel of contract messages between the UI and the service. Parsing is the controller's job.
library;

sealed class LinkEvent {
  const LinkEvent();
}

/// The channel is open; the service sends `hello` and `state` next.
class LinkUp extends LinkEvent {
  const LinkUp();
}

/// One JSON object from the service.
class LinkLine extends LinkEvent {
  const LinkLine(this.json);

  final String json;
}

/// The service is not running or dropped us. The link keeps retrying on its own.
class LinkDown extends LinkEvent {
  const LinkDown();
}

abstract interface class ServiceLink {
  /// Single subscription; the link opens when it is listened to.
  Stream<LinkEvent> get events;

  /// Sends one JSON object; dropped while the link is down.
  void send(String json);

  Future<void> close();
}
