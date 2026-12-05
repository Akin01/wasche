import type { JSX } from '@solidjs/web';
import type { Component } from 'solid-js';
import { AlertCircle, CheckCheck, Clock, RotateCw, X } from '../../icons';

type Style = {
  label: string;
  class: string;
  icon: Component<{ size?: number; class?: JSX.ClassValue }>;
};

const MUTED = 'text-text-muted bg-surface border-border-light';

/** WhatsApp's "typing…" cue: three bouncing dots (`.typing-dot` in global.css). */
const TypingDots: Style['icon'] = () => (
  <span class="typing-dots" aria-hidden="true">
    <span class="typing-dot" />
    <span class="typing-dot" />
    <span class="typing-dot" />
  </span>
);

/** Recipient and delivery-log states, shared by Target Contacts and Run Logs. */
export const STATUS_STYLE: Record<string, Style> = {
  queued: { label: 'Queued', class: MUTED, icon: Clock },
  // Claimed by the sender: the recipient sees "typing…" for a few seconds, then the message.
  typing: {
    label: 'Typing',
    class: 'text-info bg-info/10 border-info/30',
    icon: TypingDots
  },
  retrying: {
    label: 'Retrying',
    class: 'text-warning bg-warning/10 border-warning/30',
    icon: RotateCw
  },
  sent: {
    label: 'Sent',
    class: 'text-accent bg-accent/10 border-accent/30',
    icon: CheckCheck
  },
  failed: {
    label: 'Failed',
    class: 'text-danger bg-danger/10 border-danger/30',
    icon: AlertCircle
  },
  aborted: { label: 'Aborted', class: MUTED, icon: X },
  cancelled: { label: 'Aborted', class: MUTED, icon: X }
};

/** A delivery state as a compact chip; unknown states show their raw name. */
export default function StatusChip(props: { status: string }) {
  const style = () =>
    STATUS_STYLE[props.status.toLowerCase()] ?? { label: props.status, class: MUTED, icon: Clock };
  return (
    <span
      class={[
        'inline-flex items-center gap-1 h-5 px-1.5 rounded-md border text-[11px] font-medium whitespace-nowrap',
        style().class
      ]}
    >
      {style().icon({ size: 11 })}
      {style().label}
    </span>
  );
}
