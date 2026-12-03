import { createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Check, Copy } from '../../icons';
import type { ChatRef } from '../store';
import TipButton from '../TipButton';
import ChatAvatar from './ChatAvatar';

/** A section of a chat's Info tab. */
export const INFO_CARD = 'rounded-xl border border-border-light bg-sidebar px-4 py-3';
export const INFO_CARD_TITLE = 'text-[11px] font-bold uppercase tracking-wide text-text-muted mb-1';

/** Label and value rows of an Info card. */
export function InfoRows(props: { rows: [string, JSX.Element][] }) {
  return (
    <dl>
      <For each={props.rows}>
        {([label, value]) => (
          <div class="flex items-center justify-between gap-4 min-h-10 py-1.5 border-b border-border last:border-b-0 text-xs">
            <dt class="text-text-muted shrink-0">{label}</dt>
            <dd class="text-text-main text-right min-w-0 truncate">{value}</dd>
          </div>
        )}
      </For>
    </dl>
  );
}

/** A long identifier (group or WhatsApp ID): monospace, truncated, with a copy button. */
export function CopyValue(props: { value: string; label: string }) {
  const [copied, setCopied] = createSignal(false);
  let timer: ReturnType<typeof setTimeout> | undefined;
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(props.value);
    } catch {
      return;
    }
    setCopied(true);
    clearTimeout(timer);
    timer = setTimeout(() => setCopied(false), 1500);
  };
  return (
    <span class="flex items-center justify-end gap-1 min-w-0">
      <span class="font-mono truncate" title={props.value}>
        {props.value}
      </span>
      <TipButton
        class="w-6 h-6 p-0! shrink-0 rounded-md! flex items-center justify-center border-none! bg-transparent! text-text-muted! hover:text-text-main! hover:bg-[#2a3942]! cursor-pointer outline-none focus-visible:ring-2 focus-visible:ring-accent/70"
        aria-label={props.label}
        tip={copied() ? 'Copied' : props.label}
        onClick={copy}
      >
        <Show when={copied()} fallback={<Copy size={12} />}>
          <Check size={12} class="text-accent" />
        </Show>
      </TipButton>
    </span>
  );
}

/**
 * The top of an Info tab: the chat's photo, name and a short line under it, then optional
 * badges and actions.
 */
export function InfoProfile(props: {
  chat: ChatRef;
  title: JSX.Element;
  subtitle?: JSX.Element;
  /** Shown while the photo loads and when there is none. */
  fallback: JSX.Element;
  children?: JSX.Element;
}) {
  return (
    <div class="flex flex-col items-center text-center gap-1 px-2 pt-1 pb-2">
      <ChatAvatar
        chat={props.chat}
        size={72}
        class="border border-border-light"
        fallback={props.fallback}
      />
      <h4 class="mt-2 max-w-full text-[15px] font-semibold text-text-main break-words leading-5">
        {props.title}
      </h4>
      <Show when={props.subtitle}>
        <p class="max-w-full text-xs text-text-muted tabular-nums truncate">{props.subtitle}</p>
      </Show>
      <Show when={props.children}>
        <div class="mt-2 flex flex-wrap items-center justify-center gap-2">{props.children}</div>
      </Show>
    </div>
  );
}

/** The round placeholder of an Info profile: initials, or an icon for a chat without a name. */
export function ProfileFallback(props: { children: JSX.Element }) {
  return (
    <div
      aria-hidden="true"
      class="w-[72px] h-[72px] rounded-full bg-[#202c33] border border-border-light flex items-center justify-center text-xl font-bold text-accent"
    >
      {props.children}
    </div>
  );
}
