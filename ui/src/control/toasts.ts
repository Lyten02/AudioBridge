// The one short message at the bottom of the screen.

const VISIBLE_MS = 4000;

export interface Toast {
  readonly id: number;
  readonly text: string;
}

export class Toasts {
  private toast: Toast | null = null;
  private readonly listeners = new Set<() => void>();
  private timer: ReturnType<typeof setTimeout> | undefined;

  readonly getToast = (): Toast | null => this.toast;

  readonly subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  /** Replaces the message on screen. */
  show(text: string): void {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => this.set(null), VISIBLE_MS);
    this.set({ id: (this.toast?.id ?? 0) + 1, text });
  }

  private set(toast: Toast | null): void {
    this.toast = toast;
    for (const listener of [...this.listeners]) listener();
  }
}
