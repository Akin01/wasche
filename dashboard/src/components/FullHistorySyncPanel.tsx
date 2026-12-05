import { createEffect, createMemo, createSignal, onSettled, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { AlertTriangle, CheckCircle2, Clock, History, RefreshCw } from 'lucide-solid';
import { fetchFullHistorySync, requestFullHistorySync } from './store';
import type { FullHistorySync } from './types';
import Segmented from './Segmented';
import HistorySyncProgress from './HistorySyncProgress';

type Period = '30' | '90' | '365' | 'custom';

/** Short labels fit the narrow device card; screen readers get the full words. */
const PERIODS: { value: Period; short: string; full: string }[] = [
  { value: '30', short: '30d', full: '30 days' },
  { value: '90', short: '90d', full: '90 days' },
  { value: '365', short: '1y', full: '1 year' },
  { value: 'custom', short: 'Date', full: 'Since a date' }
];

const DAY_S = 86400;
/** Longest period the daemon accepts (`MAX_FULL_SYNC_DAYS`). */
const MAX_DAYS = 3650;
/** How long after a successful answer the count of arriving messages keeps refreshing. */
const RECEIVING_MS = 15 * 60 * 1000;

const numberFormat = new Intl.NumberFormat();
const dayFormat = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium' });
const timeFormat = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' });

/** `yyyy-mm-dd` of a local date, the value format of `<input type="date">`. */
const isoDay = (d: Date) =>
  `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
/** Local midnight of an `<input type="date">` value, in unix seconds. */
const daySeconds = (value: string) => {
  const [y, m, d] = value.split('-').map(Number);
  return Math.floor(new Date(y, m - 1, d).getTime() / 1000);
};
const daysAgo = (n: number) => isoDay(new Date(Date.now() - n * DAY_S * 1000));

/**
 * The period a request covers, as WhatsApp reads it (`days` from `from`): "Since 5 Nov 2026"
 * when it runs up to the day it was requested, else the two dates.
 */
const periodText = (r: Pick<FullHistorySync, 'from' | 'days' | 'requested_ms'>) => {
  if (!r.from) return r.days ? `Last ${r.days} days` : 'Everything the phone keeps';
  const end = r.from + (r.days ?? 0) * DAY_S;
  if (!r.days || end * 1000 >= r.requested_ms - DAY_S * 1000) {
    return `Since ${dayFormat.format(r.from * 1000)}`;
  }
  return `${dayFormat.format(r.from * 1000)} – ${dayFormat.format((end - DAY_S) * 1000)}`;
};

/** A short title for the request's state; the daemon's `message` explains refusals. */
const title = (r: FullHistorySync) => {
  if (r.state === 'pending') return 'Waiting for the phone';
  if (r.state === 'no_answer') return 'No answer from the phone';
  switch (r.response) {
    case 'success':
      return 'The phone is sending its history';
    case 'not_business':
      return "This phone can't share full history";
    case 'declined':
      return 'Declined on the phone';
    case 'time_expired':
      return 'The request expired';
    default:
      return "The phone couldn't share its history";
  }
};

/**
 * Device card section: ask the linked phone for the history of every chat over a period, and
 * show its answer. Regular WhatsApp phones refuse; the answer says so in plain words.
 */
export default function FullHistorySyncPanel(props: { accountId: string; connected: boolean }) {
  // Elements are made per panel: one card's labels cannot be moved into another's.
  const periodOptions = PERIODS.map((p) => ({
    value: p.value,
    title: p.full,
    label: (
      <>
        <span aria-hidden="true">{p.short}</span>
        <span class="sr-only">{p.full}</span>
      </>
    )
  }));
  const [request, setRequest] = createSignal<FullHistorySync | null>(null);
  const [period, setPeriod] = createSignal<Period>('90');
  const [since, setSince] = createSignal(daysAgo(30));
  const [sending, setSending] = createSignal(false);
  const [error, setError] = createSignal<string | null>(null);

  const load = async () => {
    try {
      setRequest(await fetchFullHistorySync(props.accountId));
    } catch {
      // The panel keeps the last known answer; the next poll tries again.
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

  /** The period to ask for: `from` (unix seconds) up to today, or why the date is not valid. */
  const span = createMemo((): { from: number; days: number } | { invalid: string } => {
    const p = period();
    if (p !== 'custom') {
      const days = Number(p);
      return { from: Math.floor(Date.now() / 1000) - days * DAY_S, days };
    }
    if (!since()) return { invalid: 'Pick a date.' };
    if (since() > daysAgo(0)) return { invalid: 'Pick today or an earlier date.' };
    const from = daySeconds(since());
    const days = Math.round((daySeconds(daysAgo(0)) - from) / DAY_S) + 1;
    if (days > MAX_DAYS) return { invalid: `Pick a date within the last ${MAX_DAYS} days.` };
    return { from, days };
  });
  const invalid = () => {
    const w = span();
    return 'invalid' in w ? w.invalid : null;
  };

  const pending = () => request()?.state === 'pending';
  const buttonLabel = () => {
    if (pending()) return 'Waiting for the phone…';
    if (sending()) return 'Requesting…';
    if (period() === 'custom') {
      return since() ? `Sync since ${dayFormat.format(daySeconds(since()) * 1000)}` : 'Sync';
    }
    return period() === '365' ? 'Sync the last year' : `Sync the last ${period()} days`;
  };

  const submit = async () => {
    const w = span();
    if ('invalid' in w) return;
    setSending(true);
    setError(null);
    try {
      setRequest(await requestFullHistorySync(props.accountId, w.from, w.days));
    } catch (e: unknown) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setSending(false);
    }
  };

  const tone = () => {
    if (error()) return 'danger';
    const r = request();
    if (!r || r.state === 'pending') return 'neutral';
    return r.response === 'success' ? 'success' : 'warning';
  };
  const toneIcon = (): JSX.Element => {
    switch (tone()) {
      case 'neutral':
        return <RefreshCw size={14} class="animate-spin motion-reduce:animate-none" />;
      case 'success':
        return <CheckCircle2 size={14} />;
      case 'danger':
        return <AlertTriangle size={14} />;
      default:
        return request()?.state === 'no_answer' ? <Clock size={14} /> : <AlertTriangle size={14} />;
    }
  };

  const dateInput =
    'w-full h-8 bg-panel border border-border-light rounded-lg px-2 text-xs text-text-main tabular-nums outline-none focus:border-accent focus-visible:ring-2 focus-visible:ring-accent/40';

  return (
    <section
      class="mb-4 rounded-xl border border-border bg-surface-sunken p-3 space-y-2.5"
      aria-labelledby={`full-history-${props.accountId}`}
    >
      <div class="flex items-center gap-2">
        <History size={14} class="text-text-muted shrink-0" />
        <h3 id={`full-history-${props.accountId}`} class="m-0 text-xs font-semibold text-text-main">
          Chat history
        </h3>
      </div>

      <HistorySyncProgress accountId={props.accountId} connected={props.connected} />

      <Segmented
        label="Period to sync"
        size="xs"
        fill
        class="w-full"
        options={periodOptions}
        value={period()}
        onChange={setPeriod}
      />

      <Show when={period() === 'custom'}>
        <label class="block space-y-1">
          <span class="block text-[11px] text-text-muted">Sync every chat since</span>
          <input
            type="date"
            class={dateInput}
            value={since()}
            max={daysAgo(0)}
            onInput={(e) => setSince(e.currentTarget.value)}
          />
        </label>
        <Show when={invalid()}>
          <p class="m-0 text-[11px] text-danger" role="alert">
            {invalid()}
          </p>
        </Show>
      </Show>

      <button
        type="button"
        class="btn-secondary w-full justify-center leading-(--text-xs--line-height) disabled:opacity-60 disabled:cursor-not-allowed"
        disabled={!props.connected || sending() || pending() || !!invalid()}
        title={
          props.connected
            ? 'Ask the phone for the history of every chat since this date'
            : 'Connect this number to sync its history'
        }
        onClick={submit}
      >
        <Show when={sending() || pending()} fallback={<RefreshCw size={13} />}>
          <RefreshCw size={13} class="animate-spin motion-reduce:animate-none" />
        </Show>
        <span class="truncate">{buttonLabel()}</span>
      </button>

      <Show
        when={error() || request()}
        fallback={
          <p class="m-0 text-[11px] leading-4 text-text-muted">
            {props.connected
              ? 'Asks the phone for every chat in the period. Only the WhatsApp Business app shares it after linking.'
              : 'Connect this number to sync its history from the phone.'}
          </p>
        }
      >
        <div
          role="status"
          class={[
            'flex gap-2 rounded-lg border px-2.5 py-2 text-[11px] leading-4',
            {
              'border-border-light text-text-muted': tone() === 'neutral',
              'border-accent/40 text-accent': tone() === 'success',
              'border-warning/40 text-warning': tone() === 'warning',
              'border-danger/40 text-danger': tone() === 'danger'
            }
          ]}
        >
          <span class="shrink-0 mt-px">{toneIcon()}</span>
          <div class="min-w-0 space-y-0.5">
            <Show when={!error() && request()} fallback={<p class="m-0 font-medium">{error()}</p>}>
              {(r) => (
                <>
                  <p class="m-0 font-medium">{title(r())}</p>
                  <Show when={r().state !== 'pending' && r().response !== 'success'}>
                    <p class="m-0 text-text-muted">{r().message}</p>
                  </Show>
                  <Show when={r().response === 'success' || r().messages_received > 0}>
                    <p class="m-0 text-text-secondary tabular-nums">
                      {numberFormat.format(r().messages_received)}{' '}
                      {r().messages_received === 1 ? 'message' : 'messages'} stored so far
                    </p>
                  </Show>
                  <p class="m-0 text-text-muted">
                    {periodText(r())} · requested {timeFormat.format(r().requested_ms)}
                  </p>
                </>
              )}
            </Show>
          </div>
        </div>
      </Show>
    </section>
  );
}
