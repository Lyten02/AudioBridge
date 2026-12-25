// The other end is src-tauri/src/lib.rs; command and event names are shared with it and nothing else.
import { Channel, invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';

import type { LaunchOptions, LinkEvent, ServiceLink } from './link';

export class TauriLink implements ServiceLink {
  open(onEvent: (event: LinkEvent) => void): void {
    const channel = new Channel<LinkEvent>();
    channel.onmessage = onEvent;
    invoke('link_open', { events: channel }).catch((e: unknown) => {
      console.error(`level=error component=tauri-link phase=open reason="${String(e)}"`);
      onEvent({ kind: 'down' });
    });
  }

  send(json: string): void {
    invoke('link_send', { json }).catch((e: unknown) => {
      console.error(`level=error component=tauri-link phase=send reason="${String(e)}"`);
    });
  }
}

export const launchOptions = (): Promise<LaunchOptions> => invoke('launch_options');

/** A later `audiobridge-ui --pair` was handed over to this window. */
export const onPairRequest = (show: () => void): void => {
  void listen('pair', show);
};
