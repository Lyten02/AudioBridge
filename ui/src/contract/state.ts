// The service state of docs/UI-CONTRACT.md as immutable types.
import { choiceOf, JsonObject } from './json';

const LINK_STATES = ['connected', 'connecting', 'offline', 'dormant'] as const;
const LINK_PATHS = ['lan', 'tailscale', 'direct', 'relay'] as const;
const PC_AUDIO_STATES = ['off', 'idle', 'playing', 'blocked'] as const;
const MIC_STATES = ['off', 'waiting', 'live', 'blocked'] as const;
const MIC_BLOCKS = ['phone_app', 'permission', 'no_cable', 'offline'] as const;
const SETUP_STEPS = ['notifications', 'microphone', 'battery', 'autostart'] as const;
/** What two or three headphone taps do, in the order the menu shows them. */
export const TAP_ACTIONS = ['play_pause', 'next', 'previous', 'volume_up', 'volume_down', 'none'] as const;

export type LinkState = (typeof LINK_STATES)[number];
export type LinkPath = (typeof LINK_PATHS)[number];
export type PcAudioState = (typeof PC_AUDIO_STATES)[number];
export type MicState = (typeof MIC_STATES)[number];
export type MicBlock = (typeof MIC_BLOCKS)[number];
export type SetupStep = (typeof SETUP_STEPS)[number];
export type TapAction = (typeof TAP_ACTIONS)[number];

export interface UiState {
  /** The global switch: false = the user turned AudioBridge off on this device. */
  readonly service: boolean;
  readonly self: Device;
  readonly peers: readonly Device[];
  /** `level` is checked and dropped: no screen shows it, and it moves 20 times a second. */
  readonly pcAudio: { readonly state: PcAudioState };
  readonly mic: MicStream;
  readonly media: Media | null;
  /** Phone only: steps still missing. */
  readonly setup: readonly SetupStep[];
}

export interface Device {
  readonly id: string;
  readonly name: string;
  readonly kind: 'pc' | 'phone';
  readonly os: 'linux' | 'windows' | 'android' | null;
  readonly app: string | null;
  /** Null for the device this UI runs on. */
  readonly link: DeviceLink | null;
  /** Setting keys that can be changed right now. */
  readonly caps: readonly string[];
  readonly settings: Settings;
}

export interface DeviceLink {
  readonly state: LinkState;
  readonly path: LinkPath | null;
  readonly pingMs: number | null;
  readonly bufferMs: number | null;
  readonly kbps: number | null;
}

/** Settings of a PC or a phone; null = the owner has not reported that key. */
export interface Settings {
  readonly audio: boolean | null;
  readonly mic: boolean | null;
  readonly micDefault: boolean | null;
  readonly micReady: boolean | null;
  readonly batteryPaused: boolean | null;
  readonly volume: number | null;
  readonly muted: boolean | null;
  /** The phone's own settings only: PCs whose sound is muted on it. A PC sees its own entry as `muted`. */
  readonly mutedPcs: readonly string[] | null;
  readonly phoneOnly: boolean | null;
  readonly autostart: boolean | null;
  readonly headset: Headset | null;
}

/** Headphone buttons on the phone. Always sent as a whole object. */
export interface Headset {
  readonly enabled: boolean;
  readonly single: boolean;
  readonly double: TapAction;
  readonly triple: TapAction;
  /** The PC the buttons control; null = automatic. */
  readonly target: string | null;
}

export interface MicStream {
  readonly state: MicState;
  readonly reason: MicBlock | null;
  readonly usedBy: readonly string[];
}

export interface Media {
  readonly playing: boolean;
  readonly app: string;
  readonly title: string;
  readonly artist: string;
  /** Id of the PC that plays. */
  readonly peer: string;
}

export function parseState(json: unknown): UiState {
  const o = new JsonObject(json, 'state');
  const streams = o.object('streams');
  const pcAudio = streams.object('pcAudio');
  const mic = streams.object('mic');
  pcAudio.number('level');
  return {
    service: o.bool('service'),
    self: device(o.object('self')),
    peers: o.list('peers', (value, path) => device(new JsonObject(value, path))),
    pcAudio: { state: pcAudio.choice('state', PC_AUDIO_STATES) },
    mic: {
      state: mic.choice('state', MIC_STATES),
      reason: mic.maybe('reason', (key) => mic.choice(key, MIC_BLOCKS)),
      usedBy: mic.strings('usedBy'),
    },
    media: o.maybe('media', (key) => media(o.object(key))),
    setup: o.list('setup', (value, path) => choiceOf(value, path, SETUP_STEPS)),
  };
}

const device = (o: JsonObject): Device => ({
  id: o.string('id'),
  name: o.string('name'),
  kind: o.choice('kind', ['pc', 'phone']),
  os: o.maybe('os', (key) => o.choice(key, ['linux', 'windows', 'android'])),
  app: o.maybe('app', o.string),
  link: o.maybe('link', (key) => link(o.object(key))),
  caps: o.strings('caps'),
  settings: settings(o.object('settings')),
});

const link = (o: JsonObject): DeviceLink => ({
  state: o.choice('state', LINK_STATES),
  path: o.maybe('path', (key) => o.choice(key, LINK_PATHS)),
  pingMs: whole(o, 'pingMs'),
  bufferMs: whole(o, 'bufferMs'),
  kbps: whole(o, 'kbps'),
});

const settings = (o: JsonObject): Settings => ({
  audio: o.maybe('audio', o.bool),
  mic: o.maybe('mic', o.bool),
  micDefault: o.maybe('micDefault', o.bool),
  micReady: o.maybe('micReady', o.bool),
  batteryPaused: o.maybe('batteryPaused', o.bool),
  volume: whole(o, 'volume'),
  muted: o.maybe('muted', o.bool),
  mutedPcs: o.maybe('mutedPcs', o.strings),
  phoneOnly: o.maybe('phoneOnly', o.bool),
  autostart: o.maybe('autostart', o.bool),
  headset: o.maybe('headset', (key) => headset(o.object(key))),
});

const headset = (o: JsonObject): Headset => ({
  enabled: o.bool('enabled'),
  single: o.bool('single'),
  double: o.choice('double', TAP_ACTIONS),
  triple: o.choice('triple', TAP_ACTIONS),
  target: o.maybe('target', o.string),
});

const media = (o: JsonObject): Media => ({
  playing: o.bool('playing'),
  app: o.string('app'),
  title: o.string('title'),
  artist: o.string('artist'),
  peer: o.string('peer'),
});

const whole = (o: JsonObject, key: string): number | null => {
  const value = o.maybe(key, o.number);
  return value === null ? null : Math.round(value);
};

export const isConnected = (d: Device): boolean => d.link === null || d.link.state === 'connected';

/** The value to show, or null when the control must not be on screen: only keys in `caps` can be changed. */
export const shown = <K extends keyof Settings>(d: Device, key: K): Settings[K] | null =>
  d.caps.includes(key) ? d.settings[key] : null;

export const mutedPcs = (state: UiState): readonly string[] => state.self.settings.mutedPcs ?? [];

export const allPcsMuted = (state: UiState): boolean =>
  state.peers.length > 0 && state.peers.every((pc) => mutedPcs(state).includes(pc.id));

/** `pc` is muted on this phone while others are not: then its own switch shows it, not the volume bar. */
export const mutesOnly = (state: UiState, pc: Device): boolean =>
  !allPcsMuted(state) && mutedPcs(state).includes(pc.id);

export const soundFrom = (state: UiState, pc: Device): boolean =>
  pc.settings.audio === true && !mutesOnly(state, pc);
