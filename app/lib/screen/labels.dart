/// Russian wording for contract values.
library;

import '../contract/state.dart';
import '../control/bridge_controller.dart';

extension LinkLabel on DeviceLink {
  String get label => switch (state) {
    LinkState.connected => switch (path) {
      LinkPath.lan => 'Подключено · локальная сеть',
      LinkPath.tailscale => 'Подключено · Tailscale',
      LinkPath.direct => 'Подключено · напрямую через интернет',
      LinkPath.relay => 'Подключено · через relay-сервер',
      null => 'Подключено',
    },
    LinkState.connecting => 'Подключение…',
    LinkState.offline => 'Нет связи',
    LinkState.dormant => 'Не в сети, поиск приостановлен',
  };
}

extension PcAudioLabel on PcAudioState {
  String get label => switch (this) {
    PcAudioState.off => 'Выключен',
    PcAudioState.idle => 'Тишина',
    PcAudioState.playing => 'Играет',
    PcAudioState.blocked => 'Недоступен',
  };
}

extension MicLabel on MicStream {
  String get label => switch (state) {
    MicState.off => 'Выключен',
    MicState.waiting => 'Включится, когда программа на ПК откроет микрофон',
    MicState.live => usedBy.isEmpty ? 'Используется' : 'Используется: ${usedBy.join(', ')}',
    MicState.blocked => switch (reason) {
      MicBlock.phoneApp => 'Откройте AudioBridge на телефоне',
      MicBlock.permission => 'Нет разрешения на микрофон',
      MicBlock.noCable => 'На ПК нет виртуального микрофона',
      MicBlock.offline => 'Нет связи',
      null => 'Недоступен',
    },
  };
}

extension TapLabel on TapAction {
  String get label => switch (this) {
    TapAction.playPause => 'Пауза / продолжить',
    TapAction.next => 'Следующий трек',
    TapAction.previous => 'Предыдущий трек',
    TapAction.volumeUp => 'Громкость +',
    TapAction.volumeDown => 'Громкость −',
    TapAction.nothing => 'Ничего',
  };
}

extension SetupLabel on SetupStep {
  String get label => switch (this) {
    SetupStep.notifications => 'Разрешить уведомления',
    SetupStep.microphone => 'Разрешить микрофон',
    SetupStep.battery => 'Снять ограничения батареи',
    SetupStep.autostart => 'Включить автозапуск и закрепить в «Недавних»',
  };
}

extension StatusLabel on ServiceStatus {
  String get label => switch (this) {
    ServiceStatus.connecting => 'Подключаюсь к службе AudioBridge…',
    ServiceStatus.offline => 'Служба AudioBridge не запущена',
    ServiceStatus.ready => '',
    ServiceStatus.incompatible => 'Служба и окно AudioBridge разных версий. Обновите приложение',
  };
}

extension FailureLabel on CommandFailure {
  String get label => switch (code) {
    'offline' => 'Устройство не в сети',
    'unsupported' => 'Другая сторона это пока не умеет: обновите её',
    'timeout' => 'Служба не ответила',
    _ => 'Не получилось',
  };
}
