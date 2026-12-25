// The UI's view of the service: connection status, the last state, and commands with their answers.
//
// Invariant: a setting on screen comes from `state` only; commands never edit it locally. Sliders hold their own
// value while they are dragged (drag-value.ts).
import type { Command } from '../contract/command';
import { ContractError, share } from '../contract/json';
import { CONTRACT_API, parseMessage, type ServiceMessage } from '../contract/message';
import type { UiState } from '../contract/state';
import type { LinkEvent, ServiceLink } from '../link/link';

const ANSWER_TIMEOUT_MS = 5000;

export type ServiceStatus =
  | 'connecting'
  /** The service is not running; the link keeps trying. */
  | 'offline'
  | 'ready'
  /** The service speaks another contract version or sends broken state. */
  | 'incompatible';

export interface BridgeView {
  readonly status: ServiceStatus;
  /** Null until the service has sent one and after it went away. */
  readonly state: UiState | null;
}

/** Why a command was refused: a contract error code, or `offline`/`timeout` found on this side. */
export class CommandFailure extends Error {
  constructor(
    readonly code: string,
    message = '',
  ) {
    super(message);
  }
}

interface Pending {
  done(answer: ServiceMessage): void;
  fail(failure: CommandFailure): void;
}

export class Bridge {
  private view: BridgeView = { status: 'connecting', state: null };
  private readonly listeners = new Set<() => void>();
  private readonly pending = new Map<string, Pending>();
  private nextId = 1;
  /** `hello` announced another contract version: its states are not trusted until the next connection. */
  private wrongApi = false;

  constructor(private readonly link: ServiceLink) {
    link.open((event) => this.onEvent(event));
  }

  /** For useSyncExternalStore: the same object until something on screen can change. */
  readonly getView = (): BridgeView => this.view;

  readonly subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  /** Resolves when the service accepted `command`. Rejects with CommandFailure. */
  async send(command: Command): Promise<void> {
    await this.request(command);
  }

  /** The PC's pairing URI for the QR code. A secret: show it, never log or store it. */
  async pairingUri(): Promise<string> {
    const answer = await this.request({ cmd: 'pairing' });
    if (answer.type !== 'pairing') throw new CommandFailure('failed', 'unexpected answer to pairing');
    return answer.uri;
  }

  private request(command: Command): Promise<ServiceMessage> {
    if (this.view.status !== 'ready') return Promise.reject(new CommandFailure('offline'));
    const id = String(this.nextId++);
    return new Promise((resolve, reject) => {
      const settle = (): void => {
        clearTimeout(timer);
        this.pending.delete(id);
      };
      const timer = setTimeout(() => {
        settle();
        console.warn(`level=warn component=bridge phase=answer cmd=${command.cmd} ms=${ANSWER_TIMEOUT_MS} reason=timeout`);
        reject(new CommandFailure('timeout'));
      }, ANSWER_TIMEOUT_MS);
      this.pending.set(id, {
        done: (answer) => {
          settle();
          resolve(answer);
        },
        fail: (failure) => {
          settle();
          reject(failure);
        },
      });
      this.link.send(JSON.stringify({ id, ...command }));
    });
  }

  private onEvent(event: LinkEvent): void {
    switch (event.kind) {
      case 'up':
        this.wrongApi = false;
        this.show({ status: 'connecting', state: null });
        break;
      case 'down':
        for (const waiting of [...this.pending.values()]) waiting.fail(new CommandFailure('offline'));
        this.show({ status: 'offline', state: null });
        break;
      case 'line':
        this.onLine(event.line);
        break;
    }
  }

  private onLine(line: string): void {
    let message: ServiceMessage;
    try {
      message = parseMessage(line);
    } catch (e) {
      if (!(e instanceof ContractError)) throw e;
      console.error(`level=error component=bridge phase=parse path=${e.path} reason="${e.problem}"`);
      if (e.path.startsWith('state')) this.show({ status: 'incompatible', state: null });
      return;
    }
    switch (message.type) {
      case 'hello':
        this.wrongApi = message.api !== CONTRACT_API;
        if (this.wrongApi) this.show({ status: 'incompatible', state: null });
        break;
      case 'state':
        if (!this.wrongApi) this.show({ status: 'ready', state: message.state });
        break;
      case 'ok':
      case 'pairing':
        this.pending.get(message.re)?.done(message);
        break;
      case 'error':
        this.pending.get(message.re)?.fail(new CommandFailure(message.code, message.message));
        break;
      case 'unknown':
        break;
    }
  }

  private show(next: BridgeView): void {
    const view = share(this.view, next);
    if (view === this.view) return;
    this.view = view;
    for (const listener of [...this.listeners]) listener();
  }
}
