// The hands of the volume bar: pointer, wheel and keyboard in, transforms out. React is not involved while the
// handle moves, so it is drawn in the frame of the event.
//
// Only a horizontal drag or a press counts: scrolling a list that starts on the bar never changes the volume.
import { DragValue } from '../control/drag-value';
import { direction } from '../control/gesture';

const STEP = 5;
const PAGE_STEP = 10;
/** A wheel that has just scrolled the page keeps scrolling it over a bar. */
const WHEEL_HANDOVER_MS = 300;
/** Touchpads report many small steps; this much is one notch, px. */
const WHEEL_NOTCH = 50;

const KEY_STEPS: Record<string, number> = {
  ArrowLeft: -STEP,
  ArrowDown: -STEP,
  ArrowRight: STEP,
  ArrowUp: STEP,
  PageDown: -PAGE_STEP,
  PageUp: PAGE_STEP,
  Home: -100,
  End: 100,
};

let pageWheelAt = -Infinity;
window.addEventListener('wheel', (e) => {
  if (!(e.target as Element).closest('.volume')) pageWheelAt = e.timeStamp;
}, { passive: true });

export interface VolumeHandlers {
  onChange(value: number): void;
  onMute(): void;
}

interface Press {
  id: number;
  x: number;
  y: number;
  left: number;
  width: number;
  dragging: boolean;
}

export class VolumeControl {
  private readonly value: DragValue;
  private readonly slider: HTMLElement;
  private readonly fill: HTMLElement;
  private readonly filled: HTMLElement;
  private readonly numbers: NodeListOf<Element>;
  private readonly listening = new AbortController();
  private press: Press | null = null;
  /** A touch that ended without moving; the browser's `click` decides whether it was a press. */
  private tapped = false;
  private dragEndedAt = -Infinity;
  private wheel = 0;

  constructor(
    private readonly root: HTMLElement,
    value: number,
    private readonly handlers: VolumeHandlers,
  ) {
    this.slider = root.querySelector('[role=slider]')!;
    this.fill = root.querySelector('.volume-fill')!;
    this.filled = root.querySelector('.volume-fill > .volume-content')!;
    this.numbers = root.querySelectorAll('.volume-number');
    this.value = new DragValue(value, (v) => handlers.onChange(v), () => this.draw());
    const { signal } = this.listening;
    root.addEventListener('pointerdown', (e) => this.onDown(e), { signal });
    root.addEventListener('pointermove', (e) => this.onMove(e), { signal });
    root.addEventListener('pointerup', (e) => this.onUp(e), { signal });
    root.addEventListener('pointercancel', (e) => this.onCancel(e), { signal });
    root.addEventListener('touchmove', (e) => this.onTouchMove(e), { signal, passive: false });
    root.addEventListener('click', (e) => this.onClick(e), { signal });
    root.addEventListener('wheel', (e) => this.onWheel(e), { signal, passive: false });
    this.slider.addEventListener('keydown', (e) => this.onKey(e), { signal });
    this.draw();
  }

  /** The service reported `value`. */
  remote(value: number): void {
    this.value.remote(value);
  }

  dispose(): void {
    this.listening.abort();
    this.value.dispose();
  }

  private onDown(e: PointerEvent): void {
    if (!e.isPrimary || e.button !== 0) return;
    const { left, width } = this.root.getBoundingClientRect();
    this.tapped = false;
    this.press = { id: e.pointerId, x: e.clientX, y: e.clientY, left, width, dragging: false };
    // A mouse cannot scroll by dragging, so there is nothing to wait for.
    if (e.pointerType === 'mouse' && !onMuteButton(e)) this.startDrag(e);
  }

  private onMove(e: PointerEvent): void {
    const { press } = this;
    if (!press || e.pointerId !== press.id) return;
    if (!press.dragging) {
      const way = direction(e.clientX - press.x, e.clientY - press.y);
      if (way === null) return;
      if (way === 'y') {
        this.press = null;
        return;
      }
      this.startDrag(e);
    } else {
      this.follow(e);
    }
  }

  private onUp(e: PointerEvent): void {
    if (e.pointerId !== this.press?.id) return;
    if (this.press.dragging) this.endDrag(e);
    else this.tapped = true;
    this.press = null;
  }

  private onCancel(e: PointerEvent): void {
    if (e.pointerId !== this.press?.id) return;
    if (this.press.dragging) this.endDrag(e);
    this.press = null;
  }

  private onClick(e: MouseEvent): void {
    const tapped = this.tapped;
    this.tapped = false;
    // The click that follows the end of a drag.
    if (e.timeStamp - this.dragEndedAt < 50) return;
    if (onMuteButton(e)) this.handlers.onMute();
    else if (tapped) {
      const { left, width } = this.root.getBoundingClientRect();
      this.jump(fraction(e.clientX, left, width) * 100);
    }
  }

  /** Otherwise the browser takes a quick drag for a fling of its own and ignores the next tap. */
  private onTouchMove(e: TouchEvent): void {
    if (this.press?.dragging && e.cancelable) e.preventDefault();
  }

  private onWheel(e: WheelEvent): void {
    if (e.ctrlKey || e.deltaY === 0 || Math.abs(e.deltaX) > Math.abs(e.deltaY)) return;
    if (e.timeStamp - pageWheelAt < WHEEL_HANDOVER_MS) {
      pageWheelAt = e.timeStamp;
      return;
    }
    e.preventDefault();
    this.wheel += e.deltaMode === WheelEvent.DOM_DELTA_PIXEL ? e.deltaY : e.deltaY * WHEEL_NOTCH;
    const notches = Math.trunc(this.wheel / WHEEL_NOTCH);
    if (notches === 0) return;
    this.wheel -= notches * WHEEL_NOTCH;
    // One turn of a mouse wheel is one step, however many pixels the system makes of it.
    this.jump(this.value.value - Math.sign(notches) * STEP);
  }

  private onKey(e: KeyboardEvent): void {
    if (e.ctrlKey || e.altKey || e.metaKey) return;
    const step = KEY_STEPS[e.key];
    if (step !== undefined) this.jump(this.value.value + step);
    else if ((e.key === ' ' || e.key === 'Enter') && !e.repeat) this.handlers.onMute();
    else return;
    e.preventDefault();
  }

  private startDrag(e: PointerEvent): void {
    this.press!.dragging = true;
    this.root.setPointerCapture(e.pointerId);
    this.root.classList.add('dragging');
    this.follow(e);
  }

  private follow(e: PointerEvent): void {
    const finger = fraction(e.clientX, this.press!.left, this.press!.width);
    this.value.drag(Math.round(finger * 100));
    this.draw(finger);
  }

  private endDrag(e: PointerEvent): void {
    this.dragEndedAt = e.timeStamp;
    this.root.classList.remove('dragging');
    this.value.dragEnd(this.value.value);
    this.draw();
  }

  private jump(value: number): void {
    this.value.dragEnd(Math.round(Math.min(100, Math.max(0, value))));
    this.draw();
  }

  /** `exact` is where the finger is: finer than the whole percents that are sent. */
  private draw(exact = this.value.value / 100): void {
    // The bright copy of the content slides against its clip, so it stands still and is cut exactly at the edge.
    const hidden = (1 - exact) * 100;
    this.fill.style.transform = `translateX(${-hidden}%)`;
    this.filled.style.transform = `translateX(${hidden}%)`;
    const text = String(this.value.value);
    if (this.numbers[0]!.textContent === text) return;
    for (const number of this.numbers) number.textContent = text;
    this.slider.setAttribute('aria-valuenow', text);
    this.slider.setAttribute('aria-valuetext', `${text}%`);
  }
}

const fraction = (x: number, left: number, width: number): number => Math.min(1, Math.max(0, (x - left) / width));

const onMuteButton = (e: Event): boolean => (e.target as Element).closest('.volume-mute') !== null;
