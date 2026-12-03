import { For } from 'solid-js';
import type { JSX } from '@solidjs/web';

/** A section of a chat's Info tab. */
export const INFO_CARD = 'rounded-xl border border-border-light bg-sidebar px-4 py-3.5';
export const INFO_CARD_TITLE =
  'text-[11px] font-bold uppercase tracking-wide text-text-muted mb-1.5';

/** Label and value rows of an Info card. */
export function InfoRows(props: { rows: [string, JSX.Element][] }) {
  return (
    <dl>
      <For each={props.rows}>
        {([label, value]) => (
          <div class="flex items-baseline justify-between gap-4 py-2.5 border-b border-border text-xs">
            <dt class="text-text-muted shrink-0">{label}</dt>
            <dd class="text-text-main text-right min-w-0 truncate">{value}</dd>
          </div>
        )}
      </For>
    </dl>
  );
}
