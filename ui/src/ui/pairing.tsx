// The QR code that pairs a phone with this PC. Its content is a secret: shown, never logged or stored.
import qrcode from 'qrcode-generator';
import { useEffect, useMemo, useState } from 'react';

import type { Overlays } from '../control/overlays';
import { useApp } from './app-context';
import { RoundButton } from './controls';

/** Empty modules around the code that scanners need. */
const QUIET_ZONE = 4;

export function showPairing(overlays: Overlays): void {
  overlays.show('pairing', () => (
    <>
      <h2 className="sheet-title centered">Отсканируй в AudioBridge</h2>
      <PairingCode size={280} />
    </>
  ));
}

export function PairingCode({ size = 208 }: { size?: number }) {
  const { bridge } = useApp();
  const [attempt, setAttempt] = useState(0);
  const [uri, setUri] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    let wanted = true;
    setFailed(false);
    bridge.pairingUri().then(
      (value) => wanted && setUri(value),
      () => wanted && setFailed(true),
    );
    return () => {
      wanted = false;
    };
  }, [bridge, attempt]);

  return (
    <div className="qr" style={{ width: size, height: size }}>
      {uri !== null && <QrCode text={uri} />}
      {failed && uri === null && (
        <RoundButton icon="arrow-clockwise" label="Показать QR-код снова" onPress={() => setAttempt(attempt + 1)} />
      )}
    </div>
  );
}

/** Black on white, one path. */
function QrCode({ text }: { text: string }) {
  const { path, side } = useMemo(() => {
    const code = qrcode(0, 'M');
    code.addData(text);
    code.make();
    const count = code.getModuleCount();
    let path = '';
    for (let row = 0; row < count; row++) {
      for (let col = 0; col < count; col++) {
        if (code.isDark(row, col)) path += `M${col + QUIET_ZONE} ${row + QUIET_ZONE}h1v1h-1z`;
      }
    }
    return { path, side: count + 2 * QUIET_ZONE };
  }, [text]);
  return (
    <svg viewBox={`0 0 ${side} ${side}`} shapeRendering="crispEdges" role="img" aria-label="QR-код для телефона">
      <path fill="#fff" d={`M0 0h${side}v${side}H0z`} />
      <path fill="#000" d={path} />
    </svg>
  );
}
