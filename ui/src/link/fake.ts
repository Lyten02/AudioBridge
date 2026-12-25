// A stand-in service for design work and tests: starts from a state sample of docs/ui-contract and applies commands
// to it the way the real owner of a setting would.
import type { Command } from '../contract/command';
import { isConnected, parseState } from '../contract/state';
import type { LaunchOptions, LinkEvent, ServiceLink } from './link';

const samples = import.meta.glob<string>('../../../docs/ui-contract/state-*.json', { query: '?raw', import: 'default' });

/** The state JSON of a sample by its name in docs/ui-contract; null when there is no such sample. */
export async function loadSample(name: string): Promise<string | null> {
  return (await samples[`../../../docs/ui-contract/${name}.json`]?.()) ?? null;
}

/** In a browser: `?fake=<sample name or state JSON>&pair`. */
export async function browserOptions(query: string): Promise<LaunchOptions> {
  const params = new URLSearchParams(query);
  const fake = params.get('fake') ?? 'state-pc-phone';
  return { pair: params.has('pair'), fake: fake.startsWith('{') ? fake : await loadSample(fake) };
}

/** No service at all, for the screen that says so. */
export const deadLink: ServiceLink = { open: (onEvent) => onEvent({ kind: 'down' }), send: () => {} };

interface RawDevice {
  id: string;
  kind: string;
  settings: Record<string, unknown>;
}

interface RawState {
  service: boolean;
  self: RawDevice;
  peers: RawDevice[];
  media: { playing: boolean } | null;
  setup: string[];
}

export class FakeLink implements ServiceLink {
  /** Every command received, decoded. */
  readonly commands: (Command & { id: string })[] = [];
  private readonly state: RawState;
  private onEvent: (event: LinkEvent) => void = () => {};

  constructor(
    stateJson: string,
    private readonly latencyMs = 60,
  ) {
    this.state = JSON.parse(stateJson) as RawState;
  }

  open(onEvent: (event: LinkEvent) => void): void {
    this.onEvent = onEvent;
    onEvent({ kind: 'up' });
    this.emit({ type: 'hello', api: 1, app: 'fake', self: this.state.self.kind });
    this.emit(this.state);
  }

  send(json: string): void {
    const command = JSON.parse(json) as Command & { id: string };
    this.commands.push(command);
    setTimeout(() => this.answer(command), this.latencyMs);
  }

  private answer(command: Command & { id: string }): void {
    const re = command.id;
    const error = this.apply(command);
    if (error !== null) {
      this.emit({ type: 'error', re, code: error, message: `fake: ${error}` });
    } else if (command.cmd === 'pairing') {
      this.emit({ type: 'pairing', re, uri: 'audiobridge://pair?fake=1' });
    } else {
      this.emit({ type: 'ok', re });
      this.emit(this.state);
    }
  }

  /** Returns an error code, or null when accepted. */
  private apply(command: Command): string | null {
    const { state } = this;
    switch (command.cmd) {
      case 'set':
        return this.set(command.target, command.key, command.value);
      case 'service':
        state.service = command.on;
        return null;
      case 'media':
        if (!state.media) return 'failed';
        if (command.action === 'play') state.media.playing = true;
        if (command.action === 'pause') state.media.playing = false;
        if (command.action === 'playPause') state.media.playing = !state.media.playing;
        return null;
      case 'unpair':
        state.peers = state.peers.filter((p) => p.id !== command.target);
        return null;
      case 'setup':
        state.setup = state.setup.filter((step) => step !== command.step);
        return null;
      case 'pairing':
      case 'wake':
      case 'scan':
        return null;
      default:
        return 'unsupported';
    }
  }

  private set(target: string, key: string, value: unknown): string | null {
    const { self, peers } = this.state;
    const device = target === 'self' || target === self.id ? self : peers.find((p) => p.id === target);
    if (!device) return 'invalid';
    const parsed = parseState(this.state);
    const owner = device === self ? parsed.self : parsed.peers[peers.indexOf(device)]!;
    if (!isConnected(owner)) return 'offline';
    if (!owner.caps.includes(key)) return 'unsupported';
    device.settings[key] = value;
    return null;
  }

  private emit(message: object): void {
    this.onEvent({ kind: 'line', line: JSON.stringify(message) });
  }
}
