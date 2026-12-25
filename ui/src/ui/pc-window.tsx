// The PC window: this computer on the left, the phone on the right, the player below. Narrow windows stack them.
import { type Device, isConnected, shown, type UiState } from '../contract/state';
import { useApp } from './app-context';
import { SwitchRow } from './controls';
import { DeviceCard } from './device-card';
import { DeviceVolume, HeadsetControls, MediaRow, PcSwitches } from './device-controls';
import { deviceIcon, linkLabel, micNoteOnPc } from './labels';
import { PairingCode } from './pairing';

export function PcWindow({ state }: { state: UiState }) {
  const { self, peers, media } = state;
  return (
    <>
      <div className="columns">
        <DeviceCard icon={deviceIcon(self)} title="Этот компьютер" subtitle={self.name}>
          <DeviceVolume state={state} device={self} icon="speaker-high" />
          <div className="rows">
            <PcSwitches state={state} pc={self} />
          </div>
        </DeviceCard>
        {peers.length === 0 && (
          <DeviceCard icon="device-mobile" title="Телефон" subtitle="Отсканируй в AudioBridge">
            <PairingCode />
          </DeviceCard>
        )}
        {peers.map((phone) => (
          <PhoneCard key={phone.id} state={state} phone={phone} />
        ))}
      </div>
      {media && (
        <section className="player" aria-label="Сейчас играет">
          <MediaRow state={state} media={media} />
        </section>
      )}
    </>
  );
}

function PhoneCard({ state, phone }: { state: UiState; phone: Device }) {
  const { actions } = useApp();
  const mic = shown(phone, 'mic');
  const headset = shown(phone, 'headset');
  return (
    <DeviceCard
      icon={deviceIcon(phone)}
      title={phone.name}
      subtitle={linkLabel(phone.link)}
      dimmed={!isConnected(phone) && phone.link?.state !== 'connecting'}
    >
      {isConnected(phone) && (
        <>
          <DeviceVolume state={state} device={phone} icon="headphones" />
          <div className="rows">
            {mic !== null && (
              <SwitchRow
                label="Микрофон"
                note={micNoteOnPc(state.mic)}
                value={mic && state.self.settings.mic !== false}
                onChange={(on) => actions.setMicOnPc(state, phone, on)}
              />
            )}
            {headset && <HeadsetControls state={state} phone={phone} headset={headset} />}
          </div>
        </>
      )}
    </DeviceCard>
  );
}
