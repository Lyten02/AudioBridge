// Controls used by both the PC window and the phone: the volume of a device, its on/off settings, the headset
// buttons and the player.
import { SELF, type MediaAction } from '../contract/command';
import {
  allPcsMuted, type Device, type Headset, type Media, shown, soundFrom, TAP_ACTIONS, type UiState,
} from '../contract/state';
import { useApp } from './app-context';
import { ChoiceRow } from './choice-row';
import { RoundButton, SwitchRow } from './controls';
import type { IconName } from './icon';
import { TAP_LABELS } from './labels';
import { VolumeBar } from './volume-bar';

interface DeviceVolumeProps {
  state: UiState;
  device: Device;
  icon: IconName;
  label?: string;
}

/** Nothing when the device does not let its volume be changed. */
export function DeviceVolume({ state, device, icon, label = 'Громкость' }: DeviceVolumeProps) {
  const { actions } = useApp();
  const volume = shown(device, 'volume');
  if (volume === null) return null;
  const muted = shown(device, 'muted');
  const mutesPcs = device.caps.includes('mutedPcs') && state.peers.length > 0;
  const mute = (on: boolean): void => {
    if (muted !== null) actions.set(state, device, 'muted', on);
    else actions.muteAllPcs(state, on);
  };
  return (
    <VolumeBar
      icon={icon}
      label={label}
      value={volume}
      muted={muted ?? (mutesPcs && allPcsMuted(state))}
      onChange={(v) => actions.set(state, device, 'volume', v)}
      onMute={muted !== null || mutesPcs ? mute : undefined}
    />
  );
}

/** The switches of a PC, in the window of that PC and in its sheet on the phone. */
export function PcSwitches({ state, pc }: { state: UiState; pc: Device }) {
  const { actions } = useApp();
  const onPhone = state.self.kind === 'phone';
  const audio = shown(pc, 'audio');
  const setAudio = (on: boolean): void =>
    onPhone ? actions.setSoundOnPhone(state, pc, on) : actions.set(state, pc, 'audio', on);
  const row = (key: 'phoneOnly' | 'mic' | 'micDefault' | 'autostart', label: string, icon: IconName) => {
    const value = shown(pc, key);
    if (value === null) return null;
    const set = (on: boolean): void => actions.set(state, pc, key, on);
    return <SwitchRow label={label} icon={onPhone ? icon : undefined} value={value} onChange={set} />;
  };
  return (
    <>
      {audio !== null && (
        <SwitchRow
          label="Звук на телефон"
          icon={onPhone ? 'headphones' : undefined}
          note={!onPhone && state.pcAudio.state === 'blocked' ? 'Нет доступа к звуку' : undefined}
          value={onPhone ? soundFrom(state, pc) : audio}
          onChange={setAudio}
        />
      )}
      {row('phoneOnly', 'Только на телефоне', 'speaker-slash')}
      {/* In the PC window one switch, beside the phone, stands for both ends (Actions.setMicOnPc). */}
      {onPhone && row('mic', 'Принимать микрофон', 'microphone')}
      {row('micDefault', 'Основной микрофон', 'star')}
      {row('autostart', 'Автозапуск', 'rocket-launch')}
    </>
  );
}

const TAPS = TAP_ACTIONS.map((value) => ({ value, label: TAP_LABELS[value] }));

/** The buttons of the headset connected to `phone`. */
export function HeadsetControls({ state, phone, headset }: { state: UiState; phone: Device; headset: Headset }) {
  const { actions } = useApp();
  const onPhone = state.self.kind === 'phone';
  const set = (change: Partial<Headset>): void => actions.set(state, phone, 'headset', { ...headset, ...change });
  const pcs = [
    { value: null, label: 'Автоматически' },
    ...state.peers.map((pc) => ({ value: pc.id, label: pc.name })),
  ];
  return (
    <>
      <SwitchRow label="Кнопки наушников" value={headset.enabled} onChange={(enabled) => set({ enabled })} />
      <div className={headset.enabled ? undefined : 'disabled'} inert={!headset.enabled}>
        <SwitchRow label="Один наушник" value={headset.single} onChange={(single) => set({ single })} />
        {headset.single && (
          <>
            <ChoiceRow
              label="2 касания"
              value={headset.double}
              choices={TAPS}
              menu={!onPhone}
              onChange={(double) => set({ double })}
            />
            <ChoiceRow
              label="3 касания"
              value={headset.triple}
              choices={TAPS}
              menu={!onPhone}
              onChange={(triple) => set({ triple })}
            />
          </>
        )}
        {/* Only the phone knows all its PCs. */}
        {onPhone && (
          <ChoiceRow
            label="Какой компьютер"
            value={headset.target}
            choices={pcs}
            menu={false}
            onChange={(target) => set({ target })}
          />
        )}
      </div>
    </>
  );
}

/** What is playing, with its three buttons. */
export function MediaRow({ state, media }: { state: UiState; media: Media }) {
  const { actions } = useApp();
  const target = media.peer === state.self.id ? SELF : media.peer;
  const press = (action: MediaAction) => () => actions.send({ cmd: 'media', target, action });
  return (
    <div className="media">
      <div className="media-text">
        <div className="media-title">{media.title || media.app}</div>
        {media.artist && <div className="caption">{media.artist}</div>}
      </div>
      <RoundButton icon="skip-back-fill" label="Предыдущий трек" onPress={press('previous')} />
      <RoundButton
        icon={media.playing ? 'pause-fill' : 'play-fill'}
        label={media.playing ? 'Пауза' : 'Играть'}
        filled
        onPress={press('playPause')}
      />
      <RoundButton icon="skip-forward-fill" label="Следующий трек" onPress={press('next')} />
    </div>
  );
}
