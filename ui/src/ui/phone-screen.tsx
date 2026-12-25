// The phone screen: its own controls and one card per paired PC, one of them open.
import { useState } from 'react';

import { type Device, isConnected, shown, soundFrom, type UiState } from '../contract/state';
import { useApp } from './app-context';
import { PrimaryButton, RoundButton, Tile, TileGrid } from './controls';
import { DeviceCard } from './device-card';
import { DeviceVolume, MediaRow } from './device-controls';
import { deviceIcon, linkLabel, micNoteOnPhone, SETUP } from './labels';
import { showHeadsetSheet, showPcSheet } from './phone-sheets';

export function PhoneScreen({ state }: { state: UiState }) {
  const { actions } = useApp();
  /** The PC the user opened; without one, or when it is gone, the first connected PC is open. */
  const [openId, setOpenId] = useState<string | null>(null);
  const connected = state.peers.filter(isConnected);
  const open = connected.find((pc) => pc.id === openId) ?? connected[0];
  return (
    <div className="phone-cards">
      {state.setup.length > 0 && <SetupCard state={state} />}
      {state.peers.length === 0 ? (
        <div className="phone-empty">
          <PrimaryButton icon="qr-code" label="Добавить компьютер" onPress={() => actions.send({ cmd: 'scan' })} />
        </div>
      ) : (
        <SelfCard state={state} />
      )}
      {state.peers.map((pc) =>
        pc === open ? (
          <OpenPc key={pc.id} state={state} pc={pc} />
        ) : (
          <ClosedPc key={pc.id} pc={pc} onOpen={() => setOpenId(pc.id)} />
        ),
      )}
    </div>
  );
}

function SetupCard({ state }: { state: UiState }) {
  const { actions } = useApp();
  return (
    <DeviceCard title="Разреши" compact>
      <TileGrid>
        {state.setup.map((step) => (
          <Tile
            key={step}
            icon={SETUP[step].icon}
            text={SETUP[step].label}
            label={`Разрешить: ${SETUP[step].label}`}
            on={false}
            toggles={false}
            onPress={() => actions.send({ cmd: 'setup', step })}
          />
        ))}
      </TileGrid>
    </DeviceCard>
  );
}

function SelfCard({ state }: { state: UiState }) {
  const { actions, overlays } = useApp();
  const { self } = state;
  const mic = shown(self, 'mic');
  const headset = shown(self, 'headset');
  const blocked = mic ? micNoteOnPhone(state.mic) : undefined;
  const pressMic = (): void => {
    if (mic && state.mic.reason === 'permission') actions.send({ cmd: 'setup', step: 'microphone' });
    else actions.set(state, self, 'mic', !mic);
  };
  return (
    <DeviceCard>
      <DeviceVolume state={state} device={self} icon="headphones" label="Наушники" />
      <TileGrid>
        {mic !== null && (
          <Tile
            icon={blocked === undefined ? 'microphone' : 'microphone-slash'}
            text={blocked ?? 'Микрофон'}
            label={blocked === undefined ? undefined : `Микрофон: ${blocked}`}
            on={mic && blocked === undefined}
            onPress={pressMic}
          />
        )}
        {headset && (
          <Tile
            icon="hand-tap"
            text="Кнопки"
            label={`Кнопки наушников, ${headset.enabled ? 'включены' : 'выключены'}`}
            on={headset.enabled}
            toggles={false}
            onPress={() => showHeadsetSheet(overlays)}
          />
        )}
      </TileGrid>
    </DeviceCard>
  );
}

function ClosedPc({ pc, onOpen }: { pc: Device; onOpen: () => void }) {
  const { actions, overlays } = useApp();
  const press = (): void => {
    if (isConnected(pc)) {
      onOpen();
      return;
    }
    // Unreachable: look for it now, and offer to remove it.
    actions.send({ cmd: 'wake' });
    showPcSheet(overlays, pc.id);
  };
  return (
    <DeviceCard
      icon={deviceIcon(pc)}
      title={pc.name}
      subtitle={linkLabel(pc.link)}
      compact
      dimmed={pc.link?.state === 'offline' || pc.link?.state === 'dormant'}
      onPress={press}
    />
  );
}

function OpenPc({ state, pc }: { state: UiState; pc: Device }) {
  const { actions, overlays } = useApp();
  const audio = shown(pc, 'audio');
  const phoneOnly = shown(pc, 'phoneOnly');
  const sound = soundFrom(state, pc);
  const settings = (
    <RoundButton icon="sliders-horizontal" label="Настройки компьютера" onPress={() => showPcSheet(overlays, pc.id)} />
  );
  return (
    <DeviceCard icon={deviceIcon(pc)} title={pc.name} subtitle={linkLabel(pc.link)} compact trailing={settings}>
      <DeviceVolume state={state} device={pc} icon="speaker-high" />
      {(audio !== null || phoneOnly !== null) && (
        <TileGrid>
          {audio !== null && (
            <Tile
              icon="headphones"
              text="Звук"
              label="Звук на телефон"
              on={sound}
              onPress={() => actions.setSoundOnPhone(state, pc, !sound)}
            />
          )}
          {phoneOnly !== null && (
            <Tile
              icon="speaker-slash"
              text="Тихо на ПК"
              label="Только на телефоне"
              on={phoneOnly}
              onPress={() => actions.set(state, pc, 'phoneOnly', !phoneOnly)}
            />
          )}
        </TileGrid>
      )}
      {state.media?.peer === pc.id && <MediaRow state={state} media={state.media} />}
    </DeviceCard>
  );
}
