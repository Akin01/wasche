import { createSignal, Show, untrack } from 'solid-js';
import Segmented from './Segmented';

type Choice = '365' | '730' | '1825' | 'custom';

const CHOICES: { value: Choice; label: string }[] = [
  { value: '365', label: '1 year' },
  { value: '730', label: '2 years' },
  { value: '1825', label: '5 years' },
  { value: 'custom', label: 'Custom' }
];
const PRESETS = new Set([365, 730, 1825]);
/** Longest period the daemon accepts (`MAX_FULL_SYNC_DAYS`). */
const MAX_DAYS = 3650;

/** "1 year", "3 years", "500 days". */
export const historyLength = (days: number) =>
  days % 365 === 0 ? `${days / 365} year${days === 365 ? '' : 's'}` : `${days} days`;

/**
 * How far back the phone is asked to send history when a number is linked. `onChange` only
 * gets a valid number of days: a preset when picked, a custom length when the field is committed.
 */
export default function LinkHistoryField(props: {
  days: number;
  onChange: (days: number) => void;
  disabled?: boolean;
}) {
  const initial = untrack(() => props.days);
  const [choice, setChoice] = createSignal<Choice>(
    PRESETS.has(initial) ? (String(initial) as Choice) : 'custom'
  );
  const [custom, setCustom] = createSignal(String(PRESETS.has(initial) ? 1095 : initial));
  const customDays = () => {
    const n = Number(custom());
    return Number.isInteger(n) && n >= 1 && n <= MAX_DAYS ? n : null;
  };

  const pick = (c: Choice) => {
    setChoice(c);
    if (c !== 'custom') props.onChange(Number(c));
    else if (customDays()) props.onChange(customDays()!);
  };

  return (
    <div class="space-y-2">
      <Segmented
        label="History to load when linking"
        fill
        class="w-full"
        options={CHOICES.map((c) => ({ value: c.value, label: c.label, disabled: props.disabled }))}
        value={choice()}
        onChange={pick}
      />
      <Show when={choice() === 'custom'}>
        <label class="flex items-center gap-2 text-xs text-text-muted">
          <input
            type="number"
            inputmode="numeric"
            min="1"
            max={MAX_DAYS}
            step="1"
            class="w-24 h-8 bg-panel border border-border-light rounded-lg px-2 text-xs text-text-main tabular-nums outline-none focus:border-accent focus-visible:ring-2 focus-visible:ring-accent/40 disabled:opacity-60"
            value={custom()}
            disabled={props.disabled}
            aria-invalid={customDays() === null ? 'true' : 'false'}
            onInput={(e) => setCustom(e.currentTarget.value)}
            onChange={() => {
              if (customDays()) props.onChange(customDays()!);
            }}
          />
          <span>
            days
            <Show when={customDays()}>
              {(d) => <span class="tabular-nums"> (about {(d() / 365).toFixed(1)} years)</span>}
            </Show>
          </span>
        </label>
        <Show when={customDays() === null}>
          <p class="m-0 text-[11px] text-danger" role="alert">
            Enter a whole number from 1 to {MAX_DAYS} days.
          </p>
        </Show>
      </Show>
      <p class="m-0 text-[11px] leading-relaxed text-text-muted">
        The phone sends this history once, right after linking. WhatsApp's Windows app asks for 1
        year; the phone decides what it sends and may stop sooner.
      </p>
    </div>
  );
}
