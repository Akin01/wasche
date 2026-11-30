import { Show } from 'solid-js';
import Segmented from './Segmented';
import { Clock, ShieldCheck, Zap } from '../icons';

/** Quick picks for the delay between messages, in seconds. */
export const DELAY_PRESETS = [
  { label: 'Fast', min: 10, max: 20, icon: Zap },
  { label: 'Balanced', min: 20, max: 45, icon: Clock },
  { label: 'Careful', min: 45, max: 90, icon: ShieldCheck }
];

/** Why a delay range cannot be saved, or '' when it can. */
export function delayRangeError(min: number, max: number): string {
  if (!Number.isInteger(min) || !Number.isInteger(max)) return 'Enter whole seconds.';
  if (min < 1 || max > 600) return 'Use 1 to 600 seconds.';
  if (min > max) return 'The shortest delay cannot be longer than the longest.';
  return '';
}

/** Roughly how many messages one sender gets out per hour at this range. */
export const messagesPerHour = (min: number, max: number) =>
  Math.round(3600 / Math.max(1, (min + max) / 2));

const INPUT_CLASS =
  'w-full h-8 bg-[#111b21] border border-[#2a3942] rounded-lg pl-2.5 pr-6 text-xs text-[#e9edef] font-mono tabular-nums outline-none focus:border-[#00a884] [appearance:textfield] [&::-webkit-inner-spin-button]:appearance-none [&::-webkit-outer-spin-button]:appearance-none';

/**
 * Presets plus shortest / longest inputs for the random delay between messages, with the
 * validation message under them. Values are seconds; NaN means the field is empty.
 */
export default function DelayRangeFields(props: {
  min: number;
  max: number;
  onChange: (min: number, max: number) => void;
  minRef?: (el: HTMLInputElement) => void;
}) {
  const field = (which: 'min' | 'max') => {
    const value = () => (which === 'min' ? props.min : props.max);
    return (
      <label class="block">
        <span class="block text-[11px] text-[#8696a0] mb-1">
          {which === 'min' ? 'Shortest' : 'Longest'}
        </span>
        <span class="relative block">
          <input
            ref={which === 'min' ? props.minRef : undefined}
            type="number"
            min="1"
            max="600"
            inputmode="numeric"
            class={INPUT_CLASS}
            value={Number.isNaN(value()) ? '' : value()}
            onInput={(e) => {
              const v = e.currentTarget.valueAsNumber;
              if (which === 'min') props.onChange(v, props.max);
              else props.onChange(props.min, v);
            }}
          />
          <span class="absolute right-2.5 top-1/2 -translate-y-1/2 text-[11px] text-[#8696a0] pointer-events-none">
            s
          </span>
        </span>
      </label>
    );
  };
  const error = () => delayRangeError(props.min, props.max);
  return (
    <div class="space-y-3">
      <Segmented
        label="Delay preset"
        size="sm"
        fill
        class="w-full"
        options={DELAY_PRESETS.map((p) => ({
          value: p.label,
          label: p.label,
          icon: p.icon,
          title: `${p.min}s to ${p.max}s`
        }))}
        value={DELAY_PRESETS.find((p) => p.min === props.min && p.max === props.max)?.label ?? null}
        onChange={(label) => {
          const p = DELAY_PRESETS.find((x) => x.label === label);
          if (p) props.onChange(p.min, p.max);
        }}
      />
      <div class="grid grid-cols-2 gap-2">
        {field('min')}
        {field('max')}
      </div>
      <Show when={error()}>
        <p role="alert" class="text-[11px] text-[#f15c6d] m-0">
          {error()}
        </p>
      </Show>
    </div>
  );
}
