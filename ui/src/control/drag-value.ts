// The value behind a slider: follows the service, except while the user moves it and until the service confirms the
// result (at most CONFIRM_MS). Sends at most one command per SEND_MS, always including the last value.

const SEND_MS = 50;
const CONFIRM_MS = 1000;

type Timer = ReturnType<typeof setTimeout>;

export class DragValue {
  /** The user's value; null = follow the service. */
  private local: number | null = null;
  private dragging = false;
  private lastSent: number | null = null;
  private unsent: number | null = null;
  private throttle: Timer | undefined;
  private confirm: Timer | undefined;

  /** `onShow` is called when `value` changes for any reason but the user's own move. */
  constructor(
    private reported: number,
    private readonly send: (value: number) => void,
    private readonly onShow: (value: number) => void,
  ) {}

  get value(): number {
    return this.local ?? this.reported;
  }

  /** The service reported `value`. */
  remote(value: number): void {
    if (value === this.reported) return;
    const before = this.value;
    this.reported = value;
    if (!this.dragging && this.local === value) this.release();
    if (this.value !== before) this.onShow(this.value);
  }

  drag(value: number): void {
    if (!this.dragging) {
      this.dragging = true;
      this.lastSent = null;
      clearTimeout(this.confirm);
    }
    if (value === this.value) return;
    this.local = value;
    this.offer(value);
  }

  dragEnd(value: number): void {
    this.drag(value);
    this.dragging = false;
    // Even when the handle came back to the reported value, echoes of what was sent in between are still coming.
    if (this.local === null) return;
    this.confirm = setTimeout(() => {
      const before = this.value;
      this.release();
      if (this.value !== before) this.onShow(this.value);
    }, CONFIRM_MS);
  }

  /** The last value must reach the service even if the slider disappears right after the drag. */
  dispose(): void {
    clearTimeout(this.throttle);
    clearTimeout(this.confirm);
    if (this.unsent !== null && this.unsent !== this.lastSent) this.send(this.unsent);
    this.unsent = null;
  }

  private offer(value: number): void {
    if (this.throttle !== undefined) {
      this.unsent = value;
      return;
    }
    this.unsent = null;
    if (value === this.lastSent) return;
    this.lastSent = value;
    this.send(value);
    this.throttle = setTimeout(() => {
      this.throttle = undefined;
      if (this.unsent !== null) this.offer(this.unsent);
    }, SEND_MS);
  }

  private release(): void {
    clearTimeout(this.confirm);
    this.local = null;
  }
}
