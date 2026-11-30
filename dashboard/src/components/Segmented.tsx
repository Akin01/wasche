import { createEffect, createSignal, For, onSettled, Show, type Component } from 'solid-js';
import type { JSX } from '@solidjs/web';

export interface SegmentedOption<T> {
  value: T;
  label: JSX.Element;
  icon?: Component<{ size?: number; class?: string }>;
  title?: string;
  disabled?: boolean;
}

/**
 * Radii are concentric: the track's radius is the option's radius plus the track padding
 * plus its 1px border, so the corners of the sliding pill and the track line up.
 */
const SIZES = {
  xs: { pad: 1, radius: 4, button: 'h-5! px-1.5! text-[10.5px]! gap-1' },
  sm: { pad: 2, radius: 6, button: 'h-7! px-2.5! text-xs! gap-1.5' },
  md: { pad: 4, radius: 8, button: 'h-8! px-3! text-xs! gap-1.5' }
} as const;

/**
 * A row of mutually exclusive options with an indicator that slides to the selected one.
 * `mode="tabs"` exposes it as a tablist (for switching panels), otherwise as a group of
 * pressed-state buttons (for choosing a setting). `value` may match no option (no indicator).
 */
export default function Segmented<T extends string | number>(props: {
  options: readonly SegmentedOption<T>[];
  value: T | null;
  onChange: (value: T) => void;
  label: string;
  size?: keyof typeof SIZES;
  mode?: 'toggle' | 'tabs';
  /** Options share the full width equally. */
  fill?: boolean;
  class?: string;
}) {
  const size = () => SIZES[props.size ?? 'sm'];
  const buttons = new Map<T, HTMLButtonElement>();
  let track: HTMLDivElement | undefined;
  const [pill, setPill] = createSignal<{ x: number; w: number } | null>(null);
  // The first placement jumps; later ones slide.
  const [animate, setAnimate] = createSignal(false);

  const measure = () => {
    const el = props.value === null ? undefined : buttons.get(props.value);
    setPill(el ? { x: el.offsetLeft, w: el.offsetWidth } : null);
  };

  createEffect(
    () => [props.value, props.options.length] as const,
    () => measure()
  );

  onSettled(() => {
    measure();
    requestAnimationFrame(() => setAnimate(true));
    if (!track) return;
    // Labels change width (counts, fonts loading, wrapping): keep the pill on its option.
    const observer = new ResizeObserver(measure);
    observer.observe(track);
    for (const el of buttons.values()) observer.observe(el);
    return () => observer.disconnect();
  });

  const tabs = () => props.mode === 'tabs';

  return (
    <div
      ref={track}
      role={tabs() ? 'tablist' : 'group'}
      aria-label={props.label}
      class={`relative inline-flex items-center gap-0.5 bg-[#0b141a] border border-[#2a3942] ${props.class ?? ''}`}
      style={{
        padding: `${size().pad}px`,
        'border-radius': `${size().radius + size().pad + 1}px`
      }}
    >
      <Show when={pill()}>
        {(p) => (
          <span
            aria-hidden="true"
            class={`absolute left-0 bg-[#00a884]/15 border border-[#00a884]/45 pointer-events-none ${
              animate()
                ? 'transition-[transform,width] duration-200 ease-out motion-reduce:transition-none'
                : ''
            }`}
            style={{
              top: `${size().pad}px`,
              bottom: `${size().pad}px`,
              width: `${p().w}px`,
              transform: `translateX(${p().x}px)`,
              'border-radius': `${size().radius}px`
            }}
          />
        )}
      </Show>
      <For each={props.options}>
        {(opt) => {
          const active = () => props.value === opt.value;
          return (
            <button
              ref={(el) => buttons.set(opt.value, el)}
              type="button"
              role={tabs() ? 'tab' : undefined}
              aria-selected={tabs() ? (active() ? 'true' : 'false') : undefined}
              aria-pressed={tabs() ? undefined : active() ? 'true' : 'false'}
              tabindex={tabs() && !active() ? -1 : undefined}
              title={opt.title}
              disabled={opt.disabled}
              class={`relative z-10 flex items-center justify-center cursor-pointer border-none! bg-transparent! py-0! font-medium! whitespace-nowrap transition-colors outline-none focus-visible:ring-2 focus-visible:ring-accent/70 disabled:opacity-40 disabled:cursor-default ${
                size().button
              } ${props.fill ? 'flex-1 min-w-0' : ''} ${
                active() ? 'text-[#00a884]!' : 'text-[#8696a0]! hover:text-[#e9edef]!'
              }`}
              style={{ 'border-radius': `${size().radius}px` }}
              onClick={() => props.onChange(opt.value)}
              onKeyDown={(e) => {
                // Tabs: arrow keys move between options (roving focus).
                if (!tabs() || (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight')) return;
                e.preventDefault();
                const enabled = props.options.filter((o) => !o.disabled);
                const i = enabled.findIndex((o) => o.value === opt.value);
                const next =
                  enabled[
                    (i + (e.key === 'ArrowRight' ? 1 : -1) + enabled.length) % enabled.length
                  ];
                props.onChange(next.value);
                buttons.get(next.value)?.focus();
              }}
            >
              <Show when={opt.icon}>
                {(icon) => {
                  const Icon = icon();
                  return <Icon size={13} />;
                }}
              </Show>
              <span class={props.fill ? 'truncate' : ''}>{opt.label}</span>
            </button>
          );
        }}
      </For>
    </div>
  );
}
