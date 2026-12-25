// A menu under the row that opened it (PC). Arrows move, Enter chooses, Esc and a press outside close.
import { type KeyboardEvent, type ReactNode, useEffect, useLayoutEffect, useRef } from 'react';

const EDGE = 8;

interface MenuProps {
  anchor: DOMRect;
  closing: boolean;
  onClose: () => void;
  onClosed: () => void;
  children: ReactNode;
}

export function Menu({ anchor, closing, onClose, onClosed, children }: MenuProps) {
  const menu = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const element = menu.current!;
    const lowest = window.innerHeight - EDGE - element.offsetHeight;
    element.style.top = `${Math.max(EDGE, Math.min(anchor.bottom, lowest))}px`;
    element.style.right = `${document.documentElement.clientWidth - anchor.right}px`;
    (element.querySelector<HTMLElement>('[aria-checked=true]') ?? items(element)[0])?.focus();
  }, [anchor]);
  useEffect(() => {
    if (closing) onClosed();
    // Once: a menu disappears at once.
  }, [closing]);
  useEffect(() => {
    // Its row moves with the window; the menu would stay behind.
    window.addEventListener('resize', onClose);
    return () => window.removeEventListener('resize', onClose);
  });

  const onKey = (e: KeyboardEvent): void => {
    const all = items(menu.current!);
    const at = all.indexOf(document.activeElement as HTMLElement);
    const next = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: -1 }[e.key];
    if (next === undefined) return;
    e.preventDefault();
    all.at(next % all.length)?.focus();
  };

  return (
    <>
      <button type="button" className="menu-outside" tabIndex={-1} aria-label="Закрыть" onClick={onClose} />
      <div className="menu" role="menu" ref={menu} onKeyDown={onKey}>
        {children}
      </div>
    </>
  );
}

const items = (menu: HTMLElement): HTMLElement[] => [...menu.querySelectorAll<HTMLElement>('[role=menuitemradio]')];

export function MenuItem({ label, selected, onPress }: { label: string; selected: boolean; onPress: () => void }) {
  return (
    <button type="button" role="menuitemradio" className="menu-item" aria-checked={selected} onClick={onPress}>
      {label}
    </button>
  );
}
