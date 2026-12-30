// The screen of the app: the header with the main switch and, below it, the PC window or the phone screen, or what
// is in the way (service off, service not answering).
import { useEffect, useState } from 'react';

import type { UiState } from '../contract/state';
import { useApp, useBridgeView } from './app-context';
import { PrimaryButton, RoundButton, SwitchButton } from './controls';
import { Icon } from './icon';
import { showPairing } from './pairing';
import { PcWindow } from './pc-window';
import { PhoneScreen } from './phone-screen';

export function Home() {
  const { status, state } = useBridgeView();
  if (state) return <Content state={state} />;
  if (status === 'incompatible') return <Notice text="Обнови AudioBridge" />;
  if (status === 'offline') return <Notice text="Служба не отвечает" />;
  return <LateNotice text="Служба не отвечает" />;
}

function Content({ state }: { state: UiState }) {
  const { actions } = useApp();
  const onPhone = state.self.kind === 'phone';
  return (
    <div className={onPhone ? 'page phone' : 'page pc'}>
      <Header state={state} />
      {!state.service ? (
        <div className="page-center">
          {onPhone && state.self.settings.batteryPaused && (
            <div className="notice" role="status">Выключено без зарядки. Включится на зарядке.</div>
          )}
          <PrimaryButton icon="power" label="Включить" onPress={() => actions.send({ cmd: 'service', on: true })} />
        </div>
      ) : onPhone ? (
        <PhoneScreen state={state} />
      ) : (
        <PcWindow state={state} />
      )}
    </div>
  );
}

function Header({ state }: { state: UiState }) {
  const { actions, overlays } = useApp();
  const { service, peers } = state;
  const onPhone = state.self.kind === 'phone';
  return (
    <header className="header">
      <h1>AudioBridge</h1>
      {service && onPhone && (
        <RoundButton icon="plus" label="Добавить компьютер" onPress={() => actions.send({ cmd: 'scan' })} />
      )}
      {service && !onPhone && peers.length > 0 && (
        <RoundButton icon="qr-code" label="Подключить телефон" onPress={() => showPairing(overlays)} />
      )}
      <SwitchButton label="AudioBridge" on={service} onChange={(on) => actions.send({ cmd: 'service', on })} />
    </header>
  );
}

const Notice = ({ text }: { text: string }) => (
  <div className="notice" role="status">
    <Icon name="warning" size={28} />
    {text}
  </div>
);

/** Connecting is normally over in a moment; says something only when it got long. */
function LateNotice({ text }: { text: string }) {
  const [late, setLate] = useState(false);
  useEffect(() => {
    const timer = setTimeout(() => setLate(true), 2000);
    return () => clearTimeout(timer);
  }, []);
  return late && <Notice text={text} />;
}
