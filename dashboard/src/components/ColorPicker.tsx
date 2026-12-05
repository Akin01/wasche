import { createSignal, For, Show, untrack } from 'solid-js';
import Segmented from './Segmented';

type Rgb = { r: number; g: number; b: number };
type Hsv = { h: number; s: number; v: number };
type Format = 'hex' | 'rgb' | 'hsl';

const clamp = (n: number, min: number, max: number) => Math.min(max, Math.max(min, n));

function hexToRgb(hex: string): Rgb | null {
  const m = /^#?([0-9a-f]{6})$/i.exec(hex.trim());
  if (!m) return null;
  const n = parseInt(m[1], 16);
  return { r: (n >> 16) & 255, g: (n >> 8) & 255, b: n & 255 };
}
const rgbToHex = ({ r, g, b }: Rgb) =>
  `#${[r, g, b].map((c) => Math.round(c).toString(16).padStart(2, '0')).join('')}`;

function rgbToHsv({ r, g, b }: Rgb): Hsv {
  const [rn, gn, bn] = [r / 255, g / 255, b / 255];
  const max = Math.max(rn, gn, bn);
  const d = max - Math.min(rn, gn, bn);
  let h = 0;
  if (d) {
    if (max === rn) h = ((gn - bn) / d) % 6;
    else if (max === gn) h = (bn - rn) / d + 2;
    else h = (rn - gn) / d + 4;
  }
  return { h: (h * 60 + 360) % 360, s: max ? d / max : 0, v: max };
}
function hsvToRgb({ h, s, v }: Hsv): Rgb {
  const f = (n: number) => {
    const k = (n + h / 60) % 6;
    return 255 * (v - v * s * Math.max(0, Math.min(k, 4 - k, 1)));
  };
  return { r: f(5), g: f(3), b: f(1) };
}
function rgbToHsl({ r, g, b }: Rgb) {
  const { h } = rgbToHsv({ r, g, b });
  const [rn, gn, bn] = [r / 255, g / 255, b / 255];
  const max = Math.max(rn, gn, bn);
  const min = Math.min(rn, gn, bn);
  const l = (max + min) / 2;
  const s = max === min ? 0 : (max - min) / (1 - Math.abs(2 * l - 1));
  return { h, s, l };
}
function hslToRgb(h: number, s: number, l: number): Rgb {
  const a = s * Math.min(l, 1 - l);
  const f = (n: number) => {
    const k = (n + h / 30) % 12;
    return 255 * (l - a * Math.max(-1, Math.min(k - 3, 9 - k, 1)));
  };
  return { r: f(0), g: f(8), b: f(4) };
}

const FORMATS = [
  { value: 'hex' as const, label: 'HEX' },
  { value: 'rgb' as const, label: 'RGB' },
  { value: 'hsl' as const, label: 'HSL' }
];

/**
 * Color picker drawn by the app (the native picker can't be styled): a saturation and
 * brightness field, a hue strip, and the value as HEX, RGB or HSL. Both fields are keyboard
 * sliders (arrows, Shift for bigger steps). `onApply` receives `#rrggbb`.
 */
export default function ColorPicker(props: {
  value: string;
  onApply: (hex: string) => void;
  onCancel: () => void;
  disabled?: boolean;
}) {
  // Seeded once: the picker edits its own copy until Save.
  const initial = untrack(() => hexToRgb(props.value)) ?? { r: 83, g: 189, b: 235 };
  const [hsv, setHsv] = createSignal(rgbToHsv(initial));
  const [format, setFormat] = createSignal<Format>('hex');
  // Text being typed into a field; committed on Enter or blur when valid.
  const [editing, setEditing] = createSignal<Record<string, string>>({});

  const rgb = () => hsvToRgb(hsv());
  const hex = () => rgbToHex(rgb());
  const setRgb = (c: Rgb) =>
    setHsv((prev) => {
      const next = rgbToHsv(c);
      // Greys have no hue: keep the current one so the strip doesn't jump.
      return next.s === 0 ? { ...next, h: prev.h } : next;
    });

  const dragOn = (e: PointerEvent, apply: (x: number, y: number) => void) => {
    const el = e.currentTarget as HTMLElement;
    el.setPointerCapture(e.pointerId);
    el.focus();
    const r = el.getBoundingClientRect();
    const at = (ev: PointerEvent) =>
      apply(
        clamp((ev.clientX - r.left) / r.width, 0, 1),
        clamp((ev.clientY - r.top) / r.height, 0, 1)
      );
    at(e);
    const onMove = (ev: PointerEvent) => at(ev);
    const onUp = () => {
      el.removeEventListener('pointermove', onMove);
      el.removeEventListener('pointerup', onUp);
      el.removeEventListener('pointercancel', onUp);
    };
    el.addEventListener('pointermove', onMove);
    el.addEventListener('pointerup', onUp);
    el.addEventListener('pointercancel', onUp);
  };

  const fieldKey = (
    e: KeyboardEvent,
    dx: number,
    dy: number,
    apply: (dx: number, dy: number) => void
  ) => {
    const step = e.shiftKey ? 10 : 1;
    const moves: Record<string, [number, number]> = {
      ArrowLeft: [-dx * step, 0],
      ArrowRight: [dx * step, 0],
      ArrowUp: [0, -dy * step],
      ArrowDown: [0, dy * step]
    };
    const m = moves[e.key];
    if (!m) return;
    e.preventDefault();
    e.stopPropagation();
    apply(m[0], m[1]);
  };

  /** Number fields per format: label, current value, range, and how to write it back. */
  const channels = () => {
    if (format() === 'rgb') {
      const c = rgb();
      return (['r', 'g', 'b'] as const).map((k) => ({
        key: k,
        label: k.toUpperCase(),
        value: Math.round(c[k]),
        max: 255,
        set: (n: number) => setRgb({ ...rgb(), [k]: n })
      }));
    }
    const { h, s, l } = rgbToHsl(rgb());
    return [
      {
        key: 'h',
        label: 'H°',
        value: Math.round(h),
        max: 360,
        set: (n: number) => {
          const c = rgbToHsl(rgb());
          setRgb(hslToRgb(n % 360, c.s, c.l));
        }
      },
      {
        key: 's',
        label: 'S%',
        value: Math.round(s * 100),
        max: 100,
        set: (n: number) => {
          const c = rgbToHsl(rgb());
          setRgb(hslToRgb(c.h, n / 100, c.l));
        }
      },
      {
        key: 'l',
        label: 'L%',
        value: Math.round(l * 100),
        max: 100,
        set: (n: number) => {
          const c = rgbToHsl(rgb());
          setRgb(hslToRgb(c.h, c.s, n / 100));
        }
      }
    ];
  };

  const commit = (key: string, apply: (text: string) => boolean) => {
    const text = editing()[key];
    if (text !== undefined) apply(text);
    setEditing((m) => {
      const { [key]: _, ...rest } = m;
      return rest;
    });
  };

  return (
    <div
      class="space-y-2.5 pt-1"
      onKeyDown={(e) => e.key === 'Escape' && (e.stopPropagation(), props.onCancel())}
    >
      {/* Saturation (x) and brightness (y) for the current hue */}
      <div
        role="slider"
        tabindex="0"
        aria-label="Saturation and brightness"
        aria-valuetext={`Saturation ${Math.round(hsv().s * 100)}%, brightness ${Math.round(hsv().v * 100)}%`}
        class="relative h-28 rounded-lg cursor-crosshair touch-none outline-none focus-visible:ring-2 focus-visible:ring-accent"
        style={{
          background: `linear-gradient(to top, #000, transparent), linear-gradient(to right, #fff, hsl(${hsv().h} 100% 50%))`
        }}
        onPointerDown={(e) => dragOn(e, (x, y) => setHsv({ ...hsv(), s: x, v: 1 - y }))}
        onKeyDown={(e) =>
          fieldKey(e, 0.01, 0.01, (dx, dy) =>
            setHsv({ ...hsv(), s: clamp(hsv().s + dx, 0, 1), v: clamp(hsv().v - dy, 0, 1) })
          )
        }
      >
        <span
          aria-hidden="true"
          class="absolute w-3.5 h-3.5 -ml-[7px] -mt-[7px] rounded-full border-2 border-white shadow-[0_0_0_1px_rgba(0,0,0,0.4)] pointer-events-none"
          style={{ left: `${hsv().s * 100}%`, top: `${(1 - hsv().v) * 100}%`, background: hex() }}
        />
      </div>

      {/* Hue */}
      <div
        role="slider"
        tabindex="0"
        aria-label="Hue"
        aria-valuemin={0}
        aria-valuemax={360}
        aria-valuenow={Math.round(hsv().h)}
        class="relative h-3 rounded-full cursor-pointer touch-none outline-none focus-visible:ring-2 focus-visible:ring-accent"
        style={{
          background:
            'linear-gradient(to right, #f00 0%, #ff0 17%, #0f0 33%, #0ff 50%, #00f 67%, #f0f 83%, #f00 100%)'
        }}
        onPointerDown={(e) => dragOn(e, (x) => setHsv({ ...hsv(), h: Math.min(x * 360, 359.9) }))}
        onKeyDown={(e) =>
          fieldKey(e, 1, 1, (dx, dy) => setHsv({ ...hsv(), h: (hsv().h + dx - dy + 360) % 360 }))
        }
      >
        <span
          aria-hidden="true"
          class="absolute top-1/2 w-3.5 h-3.5 -ml-[7px] -mt-[7px] rounded-full border-2 border-white shadow-[0_0_0_1px_rgba(0,0,0,0.4)] pointer-events-none"
          style={{ left: `${(hsv().h / 360) * 100}%`, background: `hsl(${hsv().h} 100% 50%)` }}
        />
      </div>

      {/* Value in the chosen format */}
      <div class="flex items-center gap-2">
        <span
          aria-hidden="true"
          class="w-7 h-7 rounded-md shrink-0 ring-1 ring-inset ring-white/15"
          style={{ background: hex() }}
        />
        <Segmented
          size="xs"
          label="Color format"
          options={FORMATS}
          value={format()}
          onChange={setFormat}
        />
      </div>
      <Show
        when={format() !== 'hex'}
        fallback={
          <label class="block">
            <span class="sr-only">Hex color</span>
            <input
              class="input-field min-w-0 h-7 bg-bg rounded-md px-1.5 text-[11px] text-center font-mono tabular-nums"
              value={editing().hex ?? hex()}
              maxlength={7}
              spellcheck="false"
              onInput={(e) => setEditing({ ...editing(), hex: e.currentTarget.value })}
              onBlur={() =>
                commit('hex', (t) => {
                  const c = hexToRgb(t.startsWith('#') ? t : `#${t}`);
                  if (c) setRgb(c);
                  return !!c;
                })
              }
              onKeyDown={(e) => e.key === 'Enter' && e.currentTarget.blur()}
            />
          </label>
        }
      >
        <div class="grid grid-cols-3 gap-1.5">
          <For each={channels()}>
            {(ch) => (
              <label class="block space-y-0.5">
                <span class="block text-center text-[11px] text-text-muted font-medium">
                  {ch.label}
                </span>
                <input
                  class="input-field min-w-0 h-7 bg-bg rounded-md px-1.5 text-[11px] text-center font-mono tabular-nums"
                  inputmode="numeric"
                  aria-label={ch.label}
                  value={editing()[ch.key] ?? String(ch.value)}
                  onInput={(e) => setEditing({ ...editing(), [ch.key]: e.currentTarget.value })}
                  onBlur={() =>
                    commit(ch.key, (t) => {
                      const n = Number(t);
                      if (t.trim() === '' || !Number.isFinite(n)) return false;
                      ch.set(clamp(Math.round(n), 0, ch.max));
                      return true;
                    })
                  }
                  onKeyDown={(e) => {
                    if (e.key === 'Enter') e.currentTarget.blur();
                    if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
                      e.preventDefault();
                      const d = (e.key === 'ArrowUp' ? 1 : -1) * (e.shiftKey ? 10 : 1);
                      ch.set(clamp(ch.value + d, 0, ch.max));
                    }
                  }}
                />
              </label>
            )}
          </For>
        </div>
      </Show>

      <div class="flex items-center justify-end gap-1.5 pt-0.5">
        <button
          type="button"
          class="h-7 px-2.5 rounded-md text-xs font-medium border border-border-light bg-surface text-text-secondary hover:text-text-main outline-none focus-visible:ring-2 focus-visible:ring-accent/70"
          onClick={() => props.onCancel()}
        >
          Cancel
        </button>
        <button
          type="button"
          disabled={props.disabled}
          class="h-7 px-3 rounded-md text-xs font-semibold border border-accent bg-accent text-bg hover:bg-accent-dark disabled:opacity-40 outline-none focus-visible:ring-2 focus-visible:ring-white/70"
          onClick={() => props.onApply(hex())}
        >
          Apply {hex().toUpperCase()}
        </button>
      </div>
    </div>
  );
}
