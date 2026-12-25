import { createRoot } from 'react-dom/client';

import './styles/theme.css';
import './styles/page.css';
import './styles/controls.css';
import './styles/volume.css';
import './styles/overlays.css';

import { Actions } from './control/actions';
import { Bridge } from './control/bridge';
import { Overlays } from './control/overlays';
import { Toasts } from './control/toasts';
import { browserOptions, deadLink, FakeLink } from './link/fake';
import type { LaunchOptions, ServiceLink } from './link/link';
import { launchOptions, onPairRequest, TauriLink } from './link/tauri';
import { type App, AppContext } from './ui/app-context';
import { Home } from './ui/home';
import { OverlayHost } from './ui/overlay-host';
import { pairRequests } from './ui/pair-requests';
import { disableBrowserGestures, installPressFeedback } from './ui/press';

const inShell = '__TAURI_INTERNALS__' in window;

function openLink(options: LaunchOptions): ServiceLink {
  if (options.fake !== null) return new FakeLink(options.fake);
  return inShell ? new TauriLink() : deadLink;
}

async function start(): Promise<void> {
  const options = await (inShell ? launchOptions() : browserOptions(location.search));
  const bridge = new Bridge(openLink(options));
  const toasts = new Toasts();
  const app: App = { bridge, toasts, actions: new Actions(bridge, toasts), overlays: new Overlays() };

  const askPairing = pairRequests(app);
  if (options.pair) askPairing();
  if (inShell) onPairRequest(askPairing);

  installPressFeedback();
  disableBrowserGestures();
  createRoot(document.getElementById('root')!).render(
    <AppContext value={app}>
      <OverlayHost>
        <Home />
      </OverlayHost>
    </AppContext>,
  );
}

void start();
