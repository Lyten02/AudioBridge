// The movement of a sheet: slides in, follows the finger pulling it down, and leaves at the finger's speed.
// In a wide window it is a dialog in the middle that only fades. Only transform and opacity change.
import { closesSheet, direction, glideMs, Velocity } from '../control/gesture';

const OPEN_MS = 260;
const FADE_MS = 180;
const EASING = 'cubic-bezier(.2, .8, .2, 1)';

const wide = window.matchMedia('(min-width: 640px)');
const reducedMotion = window.matchMedia('(prefers-reduced-motion: reduce)');

interface Pull {
  id: number;
  x: number;
  y: number;
  /** Where the sheet was when the pull took it; null = not decided yet. */
  from: number | null;
}

export class SheetMotion {
  private readonly listening = new AbortController();
  private readonly resizing: ResizeObserver;
  private running: Animation[] = [];
  private pull: Pull | null = null;
  private velocity = new Velocity();
  /** Current distance below the resting place, px. */
  private y = 0;

  /** `body` is the scrolling part of `panel`; `onDismiss` is called once the user pulled the sheet away. */
  constructor(
    private readonly panel: HTMLElement,
    private readonly body: HTMLElement,
    private readonly dim: HTMLElement,
    private readonly onDismiss: () => void,
  ) {
    const { signal } = this.listening;
    panel.addEventListener('pointerdown', (e) => this.onDown(e), { signal });
    panel.addEventListener('pointermove', (e) => this.onMove(e), { signal });
    panel.addEventListener('pointerup', (e) => this.onUp(e, true), { signal });
    panel.addEventListener('pointercancel', (e) => this.onUp(e, false), { signal });
    panel.addEventListener('touchmove', (e) => this.onTouchMove(e), { signal, passive: false });
    body.addEventListener('scroll', () => this.shareTouches(), { signal, passive: true });
    this.resizing = new ResizeObserver(() => this.shareTouches());
    this.resizing.observe(body);
    this.resizing.observe(body.firstElementChild!);
  }

  enter(): void {
    if (wide.matches) this.fade(0, 1);
    else this.glide(this.panel.offsetHeight, 0, OPEN_MS);
  }

  /** Resolves when the sheet is off the screen. */
  async leave(): Promise<void> {
    if (wide.matches) return this.fade(1, 0);
    const from = this.catch();
    const height = this.panel.offsetHeight;
    return this.glide(from, height, glideMs(height - from, this.velocity.at(performance.now())));
  }

  dispose(): void {
    this.listening.abort();
    this.resizing.disconnect();
    for (const animation of this.running) animation.cancel();
  }

  /** The browser scrolls the content; pulling down from its top, or anywhere when nothing scrolls, is ours. */
  private shareTouches(): void {
    const { body } = this;
    const scrolls = body.scrollHeight > body.clientHeight + 1;
    body.style.touchAction = !scrolls ? 'none' : body.scrollTop <= 0 ? 'pan-down' : 'pan-y';
  }

  private onDown(e: PointerEvent): void {
    if (!e.isPrimary || e.pointerType === 'mouse' || wide.matches) return;
    this.pull = { id: e.pointerId, x: e.clientX, y: e.clientY, from: null };
    this.velocity = new Velocity();
  }

  private onMove(e: PointerEvent): void {
    const { pull } = this;
    if (!pull || e.pointerId !== pull.id) return;
    if (pull.from === null) {
      const way = direction(e.clientX - pull.x, e.clientY - pull.y);
      if (way === null) return;
      const ours = way === 'y' && (e.clientY > pull.y || this.running.length > 0);
      if (!ours) {
        this.pull = null;
        return;
      }
      pull.from = this.catch();
      pull.y = e.clientY;
      this.panel.setPointerCapture(e.pointerId);
    }
    this.place(Math.max(0, pull.from + e.clientY - pull.y));
    this.velocity.add(e.timeStamp, e.clientY);
  }

  private onUp(e: PointerEvent, released: boolean): void {
    if (e.pointerId !== this.pull?.id) return;
    const pulled = this.pull.from !== null;
    this.pull = null;
    if (!pulled) return;
    if (released && closesSheet(this.y, this.panel.offsetHeight, this.velocity.at(e.timeStamp))) this.onDismiss();
    else void this.glide(this.y, 0, FADE_MS);
  }

  /** Otherwise the browser takes a quick pull for a fling of its own and ignores the next tap. */
  private onTouchMove(e: TouchEvent): void {
    if (this.pull && this.pull.from !== null && e.cancelable) e.preventDefault();
  }

  /** Stops a running movement where it is. */
  private catch(): number {
    if (this.running.length > 0) {
      this.place(new DOMMatrixReadOnly(getComputedStyle(this.panel).transform).m42);
      for (const animation of this.running) animation.cancel();
      this.running = [];
    }
    return this.y;
  }

  private place(y: number): void {
    this.y = y;
    this.panel.style.transform = y === 0 ? '' : `translateY(${y}px)`;
    this.dim.style.opacity = String(this.dimAt(y));
  }

  private dimAt(y: number): number {
    return Math.max(0, 1 - y / this.panel.offsetHeight);
  }

  private async glide(from: number, to: number, ms: number): Promise<void> {
    const dims = [{ opacity: this.dimAt(from) }, { opacity: this.dimAt(to) }];
    this.place(to);
    await this.run(ms, [{ transform: `translateY(${from}px)` }, { transform: `translateY(${to}px)` }], dims);
  }

  private async fade(from: number, to: number): Promise<void> {
    this.panel.style.opacity = this.dim.style.opacity = String(to);
    const steps = [{ opacity: from }, { opacity: to }];
    await this.run(FADE_MS, steps, steps);
  }

  private async run(ms: number, panel: Keyframe[], dim: Keyframe[]): Promise<void> {
    if (reducedMotion.matches || ms === 0) return;
    const timing = { duration: ms, easing: EASING };
    const running = [this.panel.animate(panel, timing), this.dim.animate(dim, timing)];
    this.running = running;
    try {
      await running[0]!.finished;
    } catch {
      // Cancelled: the finger caught the sheet, or it is gone.
      return;
    }
    if (this.running === running) this.running = [];
  }
}
