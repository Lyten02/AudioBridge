// Russian wording and icons for contract values.
import type { CommandFailure } from '../control/bridge';
import type { Device, DeviceLink, LinkPath, MicStream, SetupStep, TapAction } from '../contract/state';
import type { IconName } from './icon';

/** The contract does not tell laptops from desktops; their names usually do. */
export function deviceIcon(device: Device): IconName {
  if (device.kind === 'phone') return 'device-mobile';
  return /laptop|notebook|ноут/i.test(device.name) ? 'laptop' : 'desktop';
}

const PATHS: Record<LinkPath, string> = {
  lan: 'Wi-Fi',
  tailscale: 'Tailscale',
  direct: 'Интернет',
  relay: 'Через сервер',
};

export function linkLabel(link: DeviceLink | null): string | undefined {
  switch (link?.state) {
    case undefined:
      return undefined;
    case 'connected': {
      const path = link!.path ? PATHS[link!.path] : 'Подключено';
      return link!.pingMs === null ? path : `${path} · ${link!.pingMs} мс`;
    }
    case 'connecting':
      return 'Подключение…';
    case 'offline':
    case 'dormant':
      return 'Не в сети';
  }
}

/** Why the microphone does not work, seen from the PC; undefined = nothing to fix. */
export function micNoteOnPc(mic: MicStream): string | undefined {
  if (mic.state !== 'blocked') return undefined;
  switch (mic.reason) {
    case 'phone_app':
      return 'Открой AudioBridge на телефоне';
    case 'permission':
      return 'Нет разрешения на телефоне';
    case 'no_cable':
      return 'Нужен VB-CABLE';
    case 'offline':
      return undefined;
    case null:
      return 'Недоступен';
  }
}

/** The same on the phone itself, short enough for a tile. */
export function micNoteOnPhone(mic: MicStream): string | undefined {
  if (mic.state !== 'blocked') return undefined;
  if (mic.reason === 'permission') return 'Нет доступа';
  return mic.reason === 'phone_app' || mic.reason === null ? 'Недоступен' : undefined;
}

export const TAP_LABELS: Record<TapAction, string> = {
  play_pause: 'Пауза',
  next: 'Следующий трек',
  previous: 'Предыдущий трек',
  volume_up: 'Громкость +',
  volume_down: 'Громкость −',
  none: 'Ничего',
};

export const SETUP: Record<SetupStep, { label: string; icon: IconName }> = {
  notifications: { label: 'Уведомления', icon: 'bell' },
  microphone: { label: 'Микрофон', icon: 'microphone' },
  battery: { label: 'Батарея', icon: 'battery-warning' },
  autostart: { label: 'Автозапуск', icon: 'rocket-launch' },
};

export function failureLabel(failure: CommandFailure): string {
  switch (failure.code) {
    case 'offline':
      return 'Не в сети';
    case 'unsupported':
      return 'Обнови AudioBridge на другом устройстве';
    case 'timeout':
      return 'Служба не отвечает';
    default:
      return 'Не получилось';
  }
}
