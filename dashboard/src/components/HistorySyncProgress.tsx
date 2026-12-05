import { createEffect, createSignal, onSettled, Show } from 'solid-js';
import { CheckCircle2, Clock, Download } from 'lucide-solid';
import { fetchHistorySyncProgress } from './store';
import type { HistorySyncRun } from './types';

/** A run that ended stays on the card this long. */
const SHOW_AFTER_MS = 30 * 60 * 1000;

const numberFormat = new Intl.NumberFormat();

const ago = (ms: number) => {
  const s = Math.max(0, Math.round(ms / 1000));
  return s < 60 ? `${s} s ago` : `${Math.round(s / 60)} min ago`;
};

/**
 * The history the phone is sending in parts (right after linking, or after a full history sync
 * request): a bar with the percent the phone reports, what is stored so far, and when the last
 * part came. Shown while parts arrive and for a while after.
 */
export default function HistorySyncProgress(props: { accountId: string; connected: boolean }) {
  const [run, setRun] = createSignal<HistorySyncRun | null>(null);
  const [now, setNow] = createSignal(Date.now());

  const load = async () => {
    try {
      setRun(await fetchHistorySyncProgress(props.accountId));
    } catch {
      // Keep the last known progress; the next poll tries again.
    }
    setNow(Date.now());
  };
  onSettled(() => {
    load();
  });

  // Every 2 s while parts arrive; otherwise every 15 s while connected, to pick up a new run.
  const pollMs = () => (run()?.state === 'receiving' ? 2000 : props.connected ? 15000 : 0);
  createEffect(
    () => pollMs(),
    (ms) => {
      if (!ms) return;
      const timer = setInterval(load, ms);
      return () => clearInterval(timer);
    }
  );

  const visible = () => {
    const r = run();
    return !!r && (r.state === 'receiving' || now() - r.last_ms < SHOW_AFTER_MS);
  };
  const percent = () => {
    const r = run();
    if (!r) return null;
    return r.state === 'done' ? 100 : r.progress;
  };
  const title = () => {
    const r = run()!;
    if (r.state === 'done') return 'History received';
    if (r.state === 'quiet')
      return `No new history for ${Math.round((now() - r.last_ms) / 60000)} min`;
    return 'Receiving history from the phone';
  };

  return (
    <Show when={visible() && run()}>
      {(r) => (
        <div
          class="rounded-lg border border-border-light bg-panel p-2.5 space-y-1.5"
          role="status"
          aria-live="polite"
        >
          <div
            class={[
              'flex items-center gap-1.5 text-xs font-semibold',
              r().state === 'done'
                ? 'text-accent'
                : r().state === 'quiet'
                  ? 'text-warning'
                  : 'text-text-main'
            ]}
          >
            {r().state === 'done' ? (
              <CheckCircle2 size={14} class="shrink-0" />
            ) : r().state === 'quiet' ? (
              <Clock size={14} class="shrink-0" />
            ) : (
              <Download size={14} class="shrink-0 text-accent" />
            )}
            <span class="min-w-0">{title()}</span>
            <Show when={percent() !== null}>
              <span class="ml-auto tabular-nums">{percent()}%</span>
            </Show>
          </div>

          <div
            class="h-1.5 rounded-full bg-surface overflow-hidden"
            role="progressbar"
            aria-label="History received"
            aria-valuemin="0"
            aria-valuemax="100"
            aria-valuenow={percent() ?? undefined}
          >
            <div
              class={[
                'h-full rounded-full transition-[width] duration-500',
                r().state === 'quiet' ? 'bg-warning' : 'bg-accent',
                percent() === null && r().state === 'receiving'
                  ? 'animate-pulse motion-reduce:animate-none'
                  : ''
              ]}
              style={{
                width: `${percent() ?? (r().state === 'receiving' ? 100 : 0)}%`
              }}
            />
          </div>

          <p class="m-0 text-[11px] text-text-muted tabular-nums">
            {numberFormat.format(r().messages)} new messages · {numberFormat.format(r().parts)}{' '}
            {r().parts === 1 ? 'part' : 'parts'}
          </p>
          <p class="m-0 text-[11px] leading-relaxed text-text-muted">
            Last part {ago(now() - r().last_ms)}.
            {r().state === 'quiet'
              ? ' The phone may have sent everything, or it went offline. If more is coming, keep WhatsApp open on the phone.'
              : r().state === 'receiving'
                ? ' Keep WhatsApp open on the phone until this finishes.'
                : ''}
          </p>
        </div>
      )}
    </Show>
  );
}
