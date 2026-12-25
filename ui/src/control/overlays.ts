// The stack of sheets and menus. Each open one is one step of the browser history, so the system "back" closes the
// top one; closing by any other way takes the step back.
import type { ReactNode } from 'react';

export interface Overlay {
  readonly id: number;
  /** Only one overlay per key: a double press opens one sheet. */
  readonly key: string;
  /** A menu beside this place; a sheet without it. */
  readonly anchor: DOMRect | null;
  /** The sliding-out is still on screen. */
  readonly closing: boolean;
  /** What had the keyboard before. */
  readonly returnTo: Element | null;
  readonly view: (close: () => void) => ReactNode;
}

export class Overlays {
  private items: readonly Overlay[] = [];
  private readonly listeners = new Set<() => void>();
  private nextId = 1;
  /** Our own history.go() has not arrived yet. */
  private travelling = false;

  constructor() {
    window.addEventListener('popstate', () => {
      if (this.travelling) this.travelling = false;
      else while (this.open().length > historyDepth()) this.closeTop();
      this.syncHistory();
    });
    // After a reload the history still has the steps of sheets that are gone.
    this.syncHistory();
  }

  readonly getItems = (): readonly Overlay[] => this.items;

  readonly subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  show(key: string, view: Overlay['view'], anchor: DOMRect | null = null): void {
    if (this.open().some((o) => o.key === key)) return;
    const overlay = { id: this.nextId++, key, view, anchor, closing: false, returnTo: document.activeElement };
    this.update([...this.items, overlay]);
  }

  close(id: number): void {
    if (!this.open().some((o) => o.id === id)) return;
    this.update(this.items.map((o) => (o.id === id ? { ...o, closing: true } : o)));
  }

  closeTop(): void {
    const top = this.open().at(-1);
    if (top) this.close(top.id);
  }

  /** The closing overlay has left the screen. */
  remove(id: number): void {
    this.update(this.items.filter((o) => o.id !== id));
  }

  private open(): readonly Overlay[] {
    return this.items.filter((o) => !o.closing);
  }

  private update(items: readonly Overlay[]): void {
    this.items = items;
    this.syncHistory();
    for (const listener of [...this.listeners]) listener();
  }

  private syncHistory(): void {
    if (this.travelling) return;
    const wanted = this.open().length;
    for (let depth = historyDepth(); depth < wanted; depth++) history.pushState({ sheets: depth + 1 }, '');
    const extra = historyDepth() - wanted;
    if (extra > 0) {
      this.travelling = true;
      history.go(-extra);
    }
  }
}

const historyDepth = (): number => (history.state as { sheets?: number } | null)?.sheets ?? 0;
