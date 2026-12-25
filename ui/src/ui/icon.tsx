// Icons of assets/icons (Phosphor), inlined into the bundle and coloured by the text around them.
import type { CSSProperties } from 'react';

const files = import.meta.glob<string>('../assets/icons/*.svg', { query: '?raw', import: 'default', eager: true });

export type IconName =
  | 'arrow-clockwise' | 'battery-warning' | 'bell' | 'caret-down' | 'check' | 'desktop' | 'device-mobile' | 'hand-tap'
  | 'headphones' | 'laptop' | 'microphone' | 'microphone-slash' | 'pause-fill' | 'play-fill' | 'plus' | 'power'
  | 'qr-code' | 'rocket-launch' | 'skip-back-fill' | 'skip-forward-fill' | 'sliders-horizontal' | 'speaker-high'
  | 'speaker-slash' | 'star' | 'trash' | 'warning' | 'x';

export function Icon({ name, size }: { name: IconName; size?: number }) {
  const style = size === undefined ? undefined : ({ '--icon': `${size}px` } as CSSProperties);
  return (
    <span
      className="icon"
      style={style}
      aria-hidden
      dangerouslySetInnerHTML={{ __html: files[`../assets/icons/${name}.svg`] ?? '' }}
    />
  );
}
