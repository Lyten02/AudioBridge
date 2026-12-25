// The transport between the screen and the AudioBridge service. It carries the lines of docs/UI-CONTRACT.md as they
// are; parsing them is contract/'s job. Implementations: tauri.ts (Linux window and Android app), fake.ts (browser,
// tests, `--fake`).

export type LinkEvent =
  /** The service is reachable; `hello` and `state` follow as lines. */
  | { kind: 'up' }
  /** The service is gone. The link keeps trying by itself. */
  | { kind: 'down' }
  /** One JSON object from the service. */
  | { kind: 'line'; line: string };

export interface ServiceLink {
  /** Starts delivering events. Called once. */
  open(onEvent: (event: LinkEvent) => void): void;
  /** Sends one JSON command. Never throws: a lost command shows up as a missing answer. */
  send(json: string): void;
}

export interface LaunchOptions {
  /** Open with the pairing code (`--pair`). */
  pair: boolean;
  /** `--fake <sample|file.json>`: the state to start the stand-in service from. */
  fake: string | null;
}
