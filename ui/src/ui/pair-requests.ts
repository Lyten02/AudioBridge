// Shows the pairing code when asked from outside the window: `audiobridge-ui --pair` (the Omarchy panel).
import type { App } from './app-context';
import { showPairing } from './pairing';

/** Returns the function that asks for the code. */
export function pairRequests({ bridge, overlays }: App): () => void {
  let asked = false;
  /** Waits for the first state. Without a phone the window itself already shows the code. */
  const answer = (): void => {
    const { state } = bridge.getView();
    if (!asked || !state) return;
    asked = false;
    if (state.service && state.self.kind === 'pc' && state.peers.length > 0) showPairing(overlays);
  };
  bridge.subscribe(answer);
  return () => {
    asked = true;
    answer();
  };
}
