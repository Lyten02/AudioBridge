// A volume as one wide bar: press or drag anywhere to set it, press the icon to mute.
// React draws what rarely changes; the handle, the number and the slider's value belong to volume-control.ts.
import { useLayoutEffect, useRef } from 'react';

import { Icon, type IconName } from './icon';
import { VolumeControl } from './volume-control';

interface VolumeBarProps {
  icon: IconName;
  label: string;
  /** 0–100, as the service reports it. */
  value: number;
  onChange: (value: number) => void;
  muted?: boolean;
  /** Undefined = this device cannot be muted. */
  onMute?: ((muted: boolean) => void) | undefined;
}

export function VolumeBar({ icon, label, value, onChange, muted = false, onMute }: VolumeBarProps) {
  const root = useRef<HTMLDivElement>(null);
  const control = useRef<VolumeControl | null>(null);
  const handlers = useRef({ onChange, onMute: () => {} });
  useLayoutEffect(() => {
    handlers.current = { onChange, onMute: () => onMute?.(!muted) };
  });
  useLayoutEffect(() => {
    const created = new VolumeControl(root.current!, value, {
      onChange: (v) => handlers.current.onChange(v),
      onMute: () => handlers.current.onMute(),
    });
    control.current = created;
    return () => created.dispose();
    // The first value only; later ones go through remote().
  }, []);
  useLayoutEffect(() => control.current!.remote(value), [value]);

  const content = (
    <span className="volume-content">
      <Icon name={muted ? 'speaker-slash' : icon} />
      <span className="volume-label">{label}</span>
      <span className="volume-number" />
    </span>
  );
  return (
    <div className={muted ? 'volume muted' : 'volume'} ref={root}>
      <div className="volume-bar" role="slider" tabIndex={0} aria-label={label} aria-valuemin={0} aria-valuemax={100}>
        {content}
        {/* Drawn twice, so the text changes colour exactly at the edge of the fill. */}
        <span className="volume-fill">{content}</span>
      </div>
      {onMute && (
        <button
          type="button"
          className="volume-mute"
          data-press
          tabIndex={-1}
          aria-label={`${label}: ${muted ? 'включить' : 'выключить'} звук`}
        />
      )}
    </div>
  );
}
