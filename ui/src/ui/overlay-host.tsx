// Draws the open sheets, menus and the message at the bottom over the screen, which cannot be reached meanwhile.
import { type ReactNode, useEffect, useLayoutEffect, useRef, useSyncExternalStore } from 'react';

import type { Overlay } from '../control/overlays';
import { useApp } from './app-context';
import { Menu } from './menu';
import { SheetMotion } from './sheet-motion';

export function OverlayHost({ children }: { children: ReactNode }) {
  const { overlays } = useApp();
  const items = useSyncExternalStore(overlays.subscribe, overlays.getItems);
  const top = items.findLast((o) => !o.closing);

  useEffect(() => {
    const onKey = (e: KeyboardEvent): void => {
      if (e.key === 'Escape') overlays.closeTop();
    };
    document.addEventListener('keydown', onKey);
    return () => document.removeEventListener('keydown', onKey);
  }, [overlays]);

  return (
    <>
      <main className="screen" inert={top !== undefined}>
        {children}
      </main>
      {items.map((overlay) => (
        <Layer key={overlay.id} overlay={overlay} active={overlay === top} />
      ))}
      <Message />
    </>
  );
}

function Layer({ overlay, active }: { overlay: Overlay; active: boolean }) {
  const { overlays } = useApp();
  const close = (): void => overlays.close(overlay.id);
  const { closing, returnTo } = overlay;
  // After the commit that made the element below reachable again.
  useEffect(() => {
    if (closing && returnTo instanceof HTMLElement) returnTo.focus({ preventScroll: true });
  }, [closing, returnTo]);

  const content = overlay.view(close);
  return (
    <div className="layer" inert={!active}>
      {overlay.anchor ? (
        <Menu anchor={overlay.anchor} closing={closing} onClose={close} onClosed={() => overlays.remove(overlay.id)}>
          {content}
        </Menu>
      ) : (
        <Sheet closing={closing} onClose={close} onClosed={() => overlays.remove(overlay.id)}>
          {content}
        </Sheet>
      )}
    </div>
  );
}

interface SheetProps {
  closing: boolean;
  onClose: () => void;
  onClosed: () => void;
  children: ReactNode;
}

/** Slides up from the bottom, or stands in the middle of a wide window. */
function Sheet({ closing, onClose, onClosed, children }: SheetProps) {
  const dim = useRef<HTMLButtonElement>(null);
  const panel = useRef<HTMLDivElement>(null);
  const body = useRef<HTMLDivElement>(null);
  const motion = useRef<SheetMotion | null>(null);
  const handlers = useRef({ onClose, onClosed });
  useLayoutEffect(() => {
    handlers.current = { onClose, onClosed };
  });
  useLayoutEffect(() => {
    const created = new SheetMotion(panel.current!, body.current!, dim.current!, () => handlers.current.onClose());
    motion.current = created;
    created.enter();
    panel.current!.focus({ preventScroll: true });
    return () => created.dispose();
  }, []);
  useLayoutEffect(() => {
    if (closing) void motion.current!.leave().then(() => handlers.current.onClosed());
  }, [closing]);

  return (
    <>
      <button type="button" className="dim" ref={dim} tabIndex={-1} aria-label="Закрыть" onClick={onClose} />
      <div className="sheet" role="dialog" aria-modal ref={panel} tabIndex={-1}>
        <div className="sheet-grip" />
        <div className="sheet-body" ref={body}>
          <div className="sheet-content">{children}</div>
        </div>
      </div>
    </>
  );
}

function Message() {
  const { toasts } = useApp();
  const toast = useSyncExternalStore(toasts.subscribe, toasts.getToast);
  return (
    <div className="toast-place" role="status">
      {toast && (
        <div className="toast" key={toast.id}>
          {toast.text}
        </div>
      )}
    </div>
  );
}
