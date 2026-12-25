/// Russian wording for contract values.
library;

import '../contract/state.dart';
import '../control/bridge_controller.dart';

extension DeviceLabel on Device {
  /// The contract does not tell laptops from desktops; their names usually do.
  String get icon => switch (kind) {
    DeviceKind.phone => 'device-mobile',
    DeviceKind.pc => RegExp('laptop|notebook|ноут', caseSensitive: false).hasMatch(name) ? 'laptop' : 'desktop',
  };
}

extension LinkLabel on DeviceLink {
  String get label => switch (state) {
    LinkState.connected => [path?.label ?? 'Подключено', if (pingMs case final ms?) '$ms мс'].join(' · '),
    LinkState.connecting => 'Подключение…',
    LinkState.offline || LinkState.dormant => 'Не в сети',
  };
}

extension on LinkPath {
  String get label => switch (this) {
    LinkPath.lan => 'Wi-Fi',
    LinkPath.tailscale => 'Tailscale',
    LinkPath.direct => 'Интернет',
    LinkPath.relay => 'Через сервер',
  };
}

extension MicBlockLabel on MicStream {
  /// Why the microphone does not work, seen from the PC; null = nothing to fix.
  String? get noteOnPc => state != MicState.blocked
      ? null
      : switch (reason) {
          MicBlock.phoneApp => 'Открой AudioBridge на телефоне',
          MicBlock.permission => 'Нет разрешения на телефоне',
          MicBlock.noCable => 'Нужен VB-CABLE',
          MicBlock.offline => null,
          null => 'Недоступен',
        };

  /// The same on the phone itself, short enough for a tile.
  String? get noteOnPhone => state != MicState.blocked
      ? null
      : switch (reason) {
          MicBlock.permission => 'Нет доступа',
          MicBlock.phoneApp || null => 'Недоступен',
          MicBlock.noCable || MicBlock.offline => null,
        };
}

extension TapLabel on TapAction {
  String get label => switch (this) {
    TapAction.playPause => 'Пауза',
    TapAction.next => 'Следующий трек',
    TapAction.previous => 'Предыдущий трек',
    TapAction.volumeUp => 'Громкость +',
    TapAction.volumeDown => 'Громкость −',
    TapAction.nothing => 'Ничего',
  };
}

extension SetupLabel on SetupStep {
  String get label => switch (this) {
    SetupStep.notifications => 'Уведомления',
    SetupStep.microphone => 'Микрофон',
    SetupStep.battery => 'Батарея',
    SetupStep.autostart => 'Автозапуск',
  };

  String get icon => switch (this) {
    SetupStep.notifications => 'bell',
    SetupStep.microphone => 'microphone',
    SetupStep.battery => 'battery-warning',
    SetupStep.autostart => 'rocket-launch',
  };
}

extension FailureLabel on CommandFailure {
  String get label => switch (code) {
    'offline' => 'Не в сети',
    'unsupported' => 'Обнови AudioBridge на другом устройстве',
    'timeout' => 'Служба не отвечает',
    _ => 'Не получилось',
  };
}
