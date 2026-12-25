// The small controls every screen is built from: buttons, switch, tile and list rows. All are real buttons, so they
// work by touch, mouse, keyboard and screen reader.
import { type ReactNode, useLayoutEffect, useRef } from 'react';

import { Icon, type IconName } from './icon';

/** A mouse gets the name of an icon button as a tooltip; on a touch screen it would pop up on a long press. */
const hovers = window.matchMedia('(hover: hover)').matches;

interface RoundButtonProps {
  icon: IconName;
  label: string;
  onPress: () => void;
  /** The light circle of play/pause. */
  filled?: boolean;
}

export function RoundButton({ icon, label, onPress, filled = false }: RoundButtonProps) {
  return (
    <button
      type="button"
      className={filled ? 'round filled' : 'round'}
      data-press
      aria-label={label}
      title={hovers ? label : undefined}
      onClick={onPress}
    >
      <Icon name={icon} />
    </button>
  );
}

/** The one button a screen without content offers. */
export function PrimaryButton({ icon, label, onPress }: { icon: IconName; label: string; onPress: () => void }) {
  return (
    <button type="button" className="primary" data-press onClick={onPress}>
      <Icon name={icon} />
      {label}
    </button>
  );
}

/** The picture of a switch; the row or button around it takes the press. */
const Knob = ({ on }: { on: boolean }) => <span className={on ? 'knob on' : 'knob'} aria-hidden />;

/** A switch alone, as in the header. */
export function SwitchButton({ label, on, onChange }: { label: string; on: boolean; onChange: (on: boolean) => void }) {
  return (
    <button
      type="button"
      role="switch"
      className="switch-button"
      data-press
      aria-checked={on}
      aria-label={label}
      onClick={() => onChange(!on)}
    >
      <Knob on={on} />
    </button>
  );
}

const RowText = ({ label, note }: { label: string; note?: string | undefined }) => (
  <span className="row-text">
    {label}
    {note !== undefined && <span className="caption">{note}</span>}
  </span>
);

interface SwitchRowProps {
  label: string;
  value: boolean;
  onChange: (on: boolean) => void;
  icon?: IconName | undefined;
  note?: string | undefined;
}

export function SwitchRow({ label, value, onChange, icon, note }: SwitchRowProps) {
  return (
    <button type="button" role="switch" className="row" data-press aria-checked={value} onClick={() => onChange(!value)}>
      {icon && <Icon name={icon} />}
      <RowText label={label} note={note} />
      <Knob on={value} />
    </button>
  );
}

interface ActionRowProps {
  label: string;
  onPress: () => void;
  icon?: IconName;
  danger?: boolean;
}

export function ActionRow({ label, onPress, icon, danger = false }: ActionRowProps) {
  return (
    <button type="button" className={danger ? 'row danger' : 'row'} data-press onClick={onPress}>
      {icon && <Icon name={icon} />}
      <RowText label={label} />
    </button>
  );
}

/** One of several values in a sheet. */
export function OptionRow({ label, selected, onPress }: { label: string; selected: boolean; onPress: () => void }) {
  return (
    <button
      type="button"
      role="radio"
      className={selected ? 'row accent' : 'row'}
      data-press
      aria-checked={selected}
      onClick={onPress}
    >
      <RowText label={label} />
      {selected && <Icon name="check" />}
    </button>
  );
}

/** A row with the current choice at its end; pressing it opens the choices beside or over it. */
export function ValueRow({ label, value, onPress }: { label: string; value: string; onPress: (row: Element) => void }) {
  return (
    <button type="button" className="row" data-press aria-haspopup="menu" onClick={(e) => onPress(e.currentTarget)}>
      <RowText label={label} />
      <span className="row-value">
        <span>{value}</span>
        <Icon name="caret-down" size={14} />
      </span>
    </button>
  );
}

interface TileProps {
  icon: IconName;
  text: string;
  on: boolean;
  onPress: () => void;
  /** For the screen reader when `text` alone is not clear. */
  label?: string | undefined;
  /** False when pressing opens something instead of switching. */
  toggles?: boolean;
}

/** A square of the phone's grid: lit while `on`. */
export function Tile({ icon, text, on, onPress, label, toggles = true }: TileProps) {
  return (
    <button
      type="button"
      className={on ? 'tile on' : 'tile'}
      data-press
      role={toggles ? 'switch' : undefined}
      aria-checked={toggles ? on : undefined}
      aria-label={label}
      onClick={onPress}
    >
      <Icon name={icon} />
      <FitText text={text} />
    </button>
  );
}

export const TileGrid = ({ children }: { children: ReactNode }) => <div className="tiles">{children}</div>;

/** One line that shrinks instead of being cut: a tile stays readable with a large system font. */
function FitText({ text }: { text: string }) {
  const box = useRef<HTMLSpanElement>(null);
  const line = useRef<HTMLSpanElement>(null);
  useLayoutEffect(() => {
    const fit = (): void => {
      const scale = Math.min(1, box.current!.clientWidth / line.current!.offsetWidth);
      line.current!.style.transform = scale < 1 ? `scale(${scale})` : '';
    };
    const observer = new ResizeObserver(fit);
    observer.observe(box.current!);
    observer.observe(line.current!);
    return () => observer.disconnect();
  }, []);
  return (
    <span className="fit" ref={box}>
      <span ref={line}>{text}</span>
    </span>
  );
}
