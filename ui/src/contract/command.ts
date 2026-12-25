// Commands to the service.
import type { Headset, SetupStep } from './state';

/** `target` of a command for the device the UI runs on. */
export const SELF = 'self';

/** Values of the `set` command by key; the keys are those of `Device.caps`. */
export interface SettingValues {
  audio: boolean;
  mic: boolean;
  micDefault: boolean;
  volume: number;
  muted: boolean;
  mutedPcs: readonly string[];
  phoneOnly: boolean;
  autostart: boolean;
  headset: Headset;
}

export type SettingKey = keyof SettingValues;

export type MediaAction = 'play' | 'pause' | 'playPause' | 'next' | 'previous';

export type Command =
  | { [K in SettingKey]: { cmd: 'set'; target: string; key: K; value: SettingValues[K] } }[SettingKey]
  /** The global switch of this device. */
  | { cmd: 'service'; on: boolean }
  | { cmd: 'media'; target: string; action: MediaAction }
  /** PC only: asks for the pairing URI. */
  | { cmd: 'pairing' }
  /** The rest is phone only. */
  | { cmd: 'unpair'; target: string }
  /** Retry unreachable PCs now. */
  | { cmd: 'wake' }
  /** Opens the system dialog of a setup step. */
  | { cmd: 'setup'; step: SetupStep }
  /** Opens the QR scanner and pairs with the result. */
  | { cmd: 'scan' };
