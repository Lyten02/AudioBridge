// Sheets of the phone: settings of one PC and the headset buttons. They stay live while open and close when what
// they are about is gone.
import { type ReactNode, useEffect, useRef } from 'react';

import { type Device, isConnected, type UiState } from '../contract/state';
import type { Overlays } from '../control/overlays';
import { useApp, useBridgeView } from './app-context';
import { ActionRow } from './controls';
import { DeviceHeader } from './device-card';
import { DeviceVolume, HeadsetControls, PcSwitches } from './device-controls';
import { deviceIcon, linkLabel } from './labels';

export function showPcSheet(overlays: Overlays, pcId: string): void {
  const content = (state: UiState): ReactNode => {
    const pc = state.peers.find((peer) => peer.id === pcId);
    return pc && <PcSettings state={state} pc={pc} />;
  };
  overlays.show('pc', (close) => <Live onGone={close}>{content}</Live>);
}

export function showHeadsetSheet(overlays: Overlays): void {
  const content = (state: UiState): ReactNode => {
    const { headset } = state.self.settings;
    return headset && <HeadsetControls state={state} phone={state.self} headset={headset} />;
  };
  overlays.show('headset', (close) => <Live onGone={close}>{content}</Live>);
}

function PcSettings({ state, pc }: { state: UiState; pc: Device }) {
  const { actions, overlays } = useApp();
  /** Asks first: getting the PC back takes its QR code. */
  const askUnpair = (): void =>
    overlays.show('unpair', (close) => (
      <>
        <h2 className="sheet-title">Удалить {pc.name}?</h2>
        <ActionRow
          icon="trash"
          label="Удалить"
          danger
          onPress={() => {
            close();
            actions.send({ cmd: 'unpair', target: pc.id });
          }}
        />
        <ActionRow icon="x" label="Отмена" onPress={close} />
      </>
    ));
  return (
    <>
      <DeviceHeader icon={deviceIcon(pc)} title={pc.name} subtitle={linkLabel(pc.link)} />
      {isConnected(pc) && <DeviceVolume state={state} device={pc} icon="speaker-high" />}
      <div className="rows">
        <PcSwitches state={state} pc={pc} />
        <ActionRow icon="trash" label="Удалить компьютер" danger onPress={askUnpair} />
      </div>
    </>
  );
}

/** `children` of the current state; null = nothing left to show. The last content stays while the sheet leaves. */
function Live({ children, onGone }: { children: (state: UiState) => ReactNode; onGone: () => void }) {
  const { state } = useBridgeView();
  const last = useRef<ReactNode>(null);
  const content = state?.service ? children(state) : null;
  const gone = !content;
  useEffect(() => {
    if (gone) onGone();
    else last.current = content;
  });
  return content || last.current;
}
