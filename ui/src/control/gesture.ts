// Decisions about finger movement, without the DOM. The slider and the sheet around it both ask `direction` about the
// same movement, so exactly one of them takes it.

/** Movement below this is still a press, px. */
const SLOP = 8;
/** A flick faster than this closes a sheet from any height, px/ms. */
const FLICK = 0.5;
const VELOCITY_WINDOW_MS = 100;

/** Which way a movement goes; null while it may still be a press. */
export function direction(dx: number, dy: number): 'x' | 'y' | null {
  if (Math.hypot(dx, dy) < SLOP) return null;
  return Math.abs(dx) > Math.abs(dy) ? 'x' : 'y';
}

/** A sheet pulled down by `y` of its `height` and let go at `velocity` px/ms (down is positive). */
export function closesSheet(y: number, height: number, velocity: number): boolean {
  if (velocity > FLICK) return true;
  return velocity > -FLICK / 2 && y > height * 0.4;
}

/** How long a released sheet needs for the rest of its way, so that it leaves at the speed of the finger. */
export function glideMs(distance: number, velocity: number): number {
  if (distance <= 0) return 0;
  // The easing starts about three times faster than its average speed.
  const matching = velocity > 0 ? (3 * distance) / velocity : 240;
  return Math.min(240, Math.max(120, matching));
}

/** Speed of the last moments of a movement. */
export class Velocity {
  private samples: { t: number; y: number }[] = [];

  add(t: number, y: number): void {
    this.samples.push({ t, y });
    while (this.samples.length > 2 && t - this.samples[0]!.t > VELOCITY_WINDOW_MS) this.samples.shift();
  }

  /** px/ms at the moment `t` of letting go; 0 after the finger stood still. */
  at(t: number): number {
    const first = this.samples[0];
    const last = this.samples.at(-1);
    if (!first || !last || t - last.t > VELOCITY_WINDOW_MS || last.t === first.t) return 0;
    return (last.y - first.y) / (last.t - first.t);
  }
}
