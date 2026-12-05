import { createEffect, createMemo, createSignal, onSettled, Show } from 'solid-js';
import { History, RefreshCw } from 'lucide-solid';
import { fetchFullHistorySync, requestFullHistorySync } from './store';
import type { FullHistorySync } from './types';
import Segmented from './Segmented';

const PERIODS = [
  { value: 30, label: '30 days' },
  { value: 90, label: '90 days' },
  { value: 365, label: '1 year' }
] as const;

/** How long after a successful answer the count of arriving messages keeps refreshing. */
const RECEIVING_MS = 15 * 60 * 1000;

const numberFormat = new Intl.NumberFormat();
const timeFormat = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' });

/**
 * Device card section: ask the linked phone for the history of every chat, and show its answer.
 * Regular WhatsApp phones refuse; the answer says so in plain words.
 */
export default function FullHistorySyncPanel(props: { accountId: string; connected: boolean }) {
  const [request, setRequest] = createSignal<FullHistorySync | null>(null);
  const [days, setDays] = createSignal<number>(90);
  const [sending, setSending] = createSignal(false);
  const [error, setError] = createSignal<string | null>(null);

  const load = async () => {
    try {
      setRequest(await fetchFullHistorySync(props.accountId));
    } catch {
      // The status line keeps the last known answer; the next poll tries again.
    }
  };
  onSettled(() => {
    load();
  });

  // Poll while the phone has not answered, then a while longer as shared history arrives.
  const pollMs = createMemo(() => {
    const r = request();
    if (!r) return 0;
    if (r.state === 'pending') return 1500;
    if (r.response === 'success' && Date.now() - (r.answered_ms ?? 0) < RECEIVING_MS) return 5000;
    return 0;
  });
  createEffect(
    () => pollMs(),
    (ms) => {
      if (!ms) return;
      const timer = setInterval(load, ms);
      return () => clearInterval(timer);
    }
  );

  const pending = () => request()?.state === 'pending';
  const submit = async () => {
    setSending(true);
    setError(null);
    try {
      setRequest(await requestFullHistorySync(props.accountId, days()));
    } catch (e: unknown) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setSending(false);
    }
  };

  const tone = () => {
    const r = request();
    if (error()) return 'text-danger';
    if (!r || r.state === 'pending' || r.response === 'success') return 'text-text-muted';
    return 'text-warning';
  };

  return (
    <section class="mb-4 space-y-2" aria-label={`Full history of ${props.accountId}`}>
      <div class="flex items-center justify-between gap-2 flex-wrap">
        <span class="text-xs text-text-muted">Full history</span>
        <Segmented
          label="Period to sync"
          size="xs"
          options={PERIODS.map((p) => ({ value: p.value, label: p.label }))}
          value={days()}
          onChange={setDays}
        />
      </div>
      <button
        type="button"
        class="btn-secondary w-full justify-center leading-(--text-xs--line-height) disabled:opacity-60 disabled:cursor-not-allowed"
        disabled={!props.connected || sending() || pending()}
        title={
          props.connected
            ? 'Ask the phone for the history of every chat'
            : 'Connect this number to sync its history'
        }
        onClick={submit}
      >
        <Show when={sending() || pending()} fallback={<History size={13} />}>
          <RefreshCw size={13} class="animate-spin motion-reduce:animate-none" />
        </Show>
        <span>
          {pending() ? 'Waiting for the phone…' : sending() ? 'Requesting…' : 'Sync full history'}
        </span>
      </button>
      <p role="status" class={['m-0 text-[11px] leading-4', tone()]}>
        <Show
          when={error() ?? request()}
          fallback={
            props.connected
              ? 'Asks the phone for every chat’s history. Only the WhatsApp Business app shares it after linking.'
              : 'Connect this number to sync its history from the phone.'
          }
        >
          {error() ?? request()?.message}
          <Show when={!error() && request()}>
            {(r) => (
              <span class="block text-text-muted">
                {r().messages_received > 0
                  ? `${numberFormat.format(r().messages_received)} messages stored · `
                  : ''}
                Requested {timeFormat.format(r().requested_ms)}
                {r().days ? ` for ${r().days} days` : ''}
              </span>
            )}
          </Show>
        </Show>
      </p>
    </section>
  );
}
