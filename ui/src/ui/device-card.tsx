// The card of one device: who it is, how it is connected, and its controls below.
import type { ReactNode } from 'react';

import { Icon, type IconName } from './icon';

interface DeviceHeaderProps {
  title: string;
  icon?: IconName | undefined;
  subtitle?: string | undefined;
  /** A button at the end. */
  trailing?: ReactNode;
  onPress?: (() => void) | undefined;
}

/** Icon, name and connection of a device; also the top of its sheet. */
export function DeviceHeader({ title, icon, subtitle, trailing, onPress }: DeviceHeaderProps) {
  const Title = onPress ? 'span' : 'h2';
  const content = (
    <>
      {icon && <Icon name={icon} size={28} />}
      <span className="device-text">
        <Title className="device-title">{title}</Title>
        {subtitle !== undefined && <span className="caption">{subtitle}</span>}
      </span>
      {trailing}
    </>
  );
  if (!onPress) return <div className="device-header">{content}</div>;
  return (
    <button type="button" className="device-header" data-press onClick={onPress}>
      {content}
    </button>
  );
}

interface DeviceCardProps extends Partial<DeviceHeaderProps> {
  /** Offline: faded. */
  dimmed?: boolean;
  /** The denser header of the phone's cards. */
  compact?: boolean;
  /** Without it the card is its header only. */
  children?: ReactNode;
}

export function DeviceCard({ title, dimmed, compact, children, ...header }: DeviceCardProps) {
  const classes = ['card', dimmed && 'dimmed', compact && 'compact', !children && 'flat'];
  return (
    <section className={classes.filter(Boolean).join(' ')}>
      {title !== undefined && <DeviceHeader title={title} {...header} />}
      {children}
    </section>
  );
}
