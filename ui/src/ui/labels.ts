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
  direct: 'Internet',
  relay: 'Via server',
};

export function linkLabel(link: DeviceLink | null): string | undefined {
  switch (link?.state) {
    case undefined:
      return undefined;
    case 'connected': {
      const path = link!.path ? PATHS[link!.path] : 'Connected';
      return link!.pingMs === null ? path : `${path} · ${link!.pingMs} ms`;
    }
    case 'connecting':
      return 'Connecting…';
    case 'offline':
    case 'dormant':
      return 'Offline';
  }
}

/** Why the microphone does not work, seen from the PC; undefined = nothing to fix. */
export function micNoteOnPc(mic: MicStream): string | undefined {
  if (mic.state !== 'blocked') return undefined;
  switch (mic.reason) {
    case 'phone_app':
      return 'Open AudioBridge on the phone';
    case 'permission':
      return 'No permission on the phone';
    case 'no_cable':
      return 'VB-CABLE required';
    case 'offline':
      return undefined;
    case null:
      return 'Unavailable';
  }
}

/** The same on the phone itself, short enough for a tile. */
export function micNoteOnPhone(mic: MicStream): string | undefined {
  if (mic.state !== 'blocked') return undefined;
  if (mic.reason === 'permission') return 'No access';
  return mic.reason === 'phone_app' || mic.reason === null ? 'Unavailable' : undefined;
}

export const TAP_LABELS: Record<TapAction, string> = {
  play_pause: 'Pause',
  next: 'Next track',
  previous: 'Previous track',
  volume_up: 'Volume +',
  volume_down: 'Volume −',
  none: 'Nothing',
};

export const SETUP: Record<SetupStep, { label: string; icon: IconName }> = {
  notifications: { label: 'Notifications', icon: 'bell' },
  microphone: { label: 'Microphone', icon: 'microphone' },
  battery: { label: 'Battery', icon: 'battery-warning' },
  autostart: { label: 'Autostart', icon: 'rocket-launch' },
};

export function failureLabel(failure: CommandFailure): string {
  switch (failure.code) {
    case 'offline':
      return 'Offline';
    case 'unsupported':
      return 'Update AudioBridge on the other device';
    case 'timeout':
      return 'Service is not responding';
    default:
      return 'Something went wrong';
  }
}
