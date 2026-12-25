// What the controls do: commands to the service, with a short message when one is refused.
// Some controls stand for two settings at once; the rules for that are here, not in the components.
import { type Command, SELF, type SettingKey, type SettingValues } from '../contract/command';
import { type Device, mutedPcs, mutesOnly, type UiState } from '../contract/state';
import { failureLabel } from '../ui/labels';
import { type Bridge, CommandFailure } from './bridge';
import type { Toasts } from './toasts';

export class Actions {
  constructor(
    private readonly bridge: Bridge,
    private readonly toasts: Toasts,
  ) {}

  send(command: Command): void {
    this.bridge.send(command).catch((e: unknown) => {
      if (!(e instanceof CommandFailure)) throw e;
      this.toasts.show(failureLabel(e));
    });
  }

  set<K extends SettingKey>(state: UiState, device: Device, key: K, value: SettingValues[K]): void {
    const target = device.id === state.self.id ? SELF : device.id;
    this.send({ cmd: 'set', target, key, value } as Command);
  }

  /** The microphone switch of the PC window: the phone gives its microphone and this PC takes it. */
  setMicOnPc(state: UiState, phone: Device, on: boolean): void {
    if (on && state.self.settings.mic === false && state.self.caps.includes('mic')) {
      this.set(state, state.self, 'mic', true);
    }
    if (phone.settings.mic !== on) this.set(state, phone, 'mic', on);
  }

  /** The sound switch of a PC on the phone: the PC sends it and this phone plays it. */
  setSoundOnPhone(state: UiState, pc: Device, on: boolean): void {
    if (on && mutesOnly(state, pc)) {
      this.set(state, state.self, 'mutedPcs', mutedPcs(state).filter((id) => id !== pc.id));
    }
    if (pc.settings.audio !== on) this.set(state, pc, 'audio', on);
  }

  /** The icon in the phone's volume bar: every PC at once. */
  muteAllPcs(state: UiState, muted: boolean): void {
    this.set(state, state.self, 'mutedPcs', muted ? state.peers.map((pc) => pc.id) : []);
  }
}
