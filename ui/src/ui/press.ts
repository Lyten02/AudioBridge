// Makes the page behave like an app: a press is visible in the frame of the touch (`:active` waits about 100 ms to
// see whether it becomes a scroll), and the browser's own menus, dragging and pinch zoom are off.
import { direction } from '../control/gesture';

export function installPressFeedback(): void {
  let pressed: Element | null = null;
  let x = 0;
  let y = 0;
  const release = (): void => {
    pressed?.removeAttribute('data-pressed');
    pressed = null;
  };
  document.addEventListener('pointerdown', (e) => {
    release();
    if (!e.isPrimary || e.button !== 0) return;
    pressed = (e.target as Element).closest('[data-press]');
    pressed?.setAttribute('data-pressed', '');
    x = e.clientX;
    y = e.clientY;
  });
  document.addEventListener('pointermove', (e) => {
    if (pressed && direction(e.clientX - x, e.clientY - y) !== null) release();
  });
  document.addEventListener('pointerup', release);
  document.addEventListener('pointercancel', release);
}

export function disableBrowserGestures(): void {
  const prevent = (e: Event): void => e.preventDefault();
  document.addEventListener('contextmenu', prevent);
  document.addEventListener('dragstart', prevent);
  const preventZoom = (e: WheelEvent): void => {
    if (e.ctrlKey) e.preventDefault();
  };
  document.addEventListener('wheel', preventZoom, { passive: false });
}
