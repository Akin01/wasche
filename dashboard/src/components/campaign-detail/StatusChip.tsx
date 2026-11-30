import type { Component } from 'solid-js';
import { AlertCircle, CheckCheck, Clock, RotateCw, Send, X } from '../../icons';

type Style = { label: string; class: string; icon: Component<{ size?: number; class?: string }> };

const MUTED = 'text-[#8696a0] bg-[#202c33] border-[#2a3942]';

/** Recipient and delivery-log states, shared by Target Contacts and Run Logs. */
export const STATUS_STYLE: Record<string, Style> = {
  queued: { label: 'Queued', class: MUTED, icon: Clock },
  typing: {
    label: 'Sending',
    class: 'text-[#53bdeb] bg-[#53bdeb]/10 border-[#53bdeb]/30',
    icon: Send
  },
  retrying: {
    label: 'Retrying',
    class: 'text-[#ffbc38] bg-[#ffbc38]/10 border-[#ffbc38]/30',
    icon: RotateCw
  },
  sent: {
    label: 'Sent',
    class: 'text-[#00a884] bg-[#00a884]/10 border-[#00a884]/30',
    icon: CheckCheck
  },
  failed: {
    label: 'Failed',
    class: 'text-[#f15c6d] bg-[#f15c6d]/10 border-[#f15c6d]/30',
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
      class={`inline-flex items-center gap-1 h-5 px-1.5 rounded-md border text-[10.5px] font-medium whitespace-nowrap ${style().class}`}
    >
      {style().icon({
        size: 11,
        class: props.status.toLowerCase() === 'typing' ? 'animate-pulse' : undefined
      })}
      {style().label}
    </span>
  );
}
