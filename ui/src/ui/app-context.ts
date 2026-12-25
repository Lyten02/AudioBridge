// What every component can reach: the service, the commands and the sheets.
import { createContext, use, useSyncExternalStore } from 'react';

import type { Actions } from '../control/actions';
import type { Bridge, BridgeView } from '../control/bridge';
import type { Overlays } from '../control/overlays';
import type { Toasts } from '../control/toasts';

export interface App {
  readonly bridge: Bridge;
  readonly actions: Actions;
  readonly overlays: Overlays;
  readonly toasts: Toasts;
}

export const AppContext = createContext<App | null>(null);

export function useApp(): App {
  const app = use(AppContext);
  if (!app) throw new Error('AppContext is missing');
  return app;
}

export function useBridgeView(): BridgeView {
  const { bridge } = useApp();
  return useSyncExternalStore(bridge.subscribe, bridge.getView);
}
