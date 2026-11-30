import { createMemo, createSignal, For, onCleanup, Show } from 'solid-js';

/** Numbers the operator chose to reveal this session, keyed by their digits. */
const [revealed, setRevealed] = createSignal<ReadonlySet<string>>(new Set());

const digitsOf = (value: string) => value.replace(/\D/g, '');

/** Dot glyphs from faint to dense, the ascii.rest look. */
const GLYPHS = ['·', '·', '•', '•', '●'];

/**
 * Stable per-number phase (FNV-1a, spread over 0..100 radians) so numbers that differ in one
 * digit still get unrelated patterns.
 */
function seedOf(digits: string): number {
  let h = 0x811c9dc5;
  for (let i = 0; i < digits.length; i++) h = Math.imul(h ^ digits.charCodeAt(i), 0x01000193);
  return ((h >>> 0) % 10000) / 100;
}

/** Glyph for one digit position: two slow sine waves crossing gives a drifting dot field. */
function glyph(seed: number, i: number, frame: number): string {
  const v =
    Math.sin(i * 1.3 + seed + frame * 0.42) + Math.sin(i * 0.55 - frame * 0.27 + seed * 1.9);
  const n = (v + 2) / 4;
  return GLYPHS[Math.min(GLYPHS.length - 1, Math.floor(n * GLYPHS.length))];
}

// One shared clock drives every mask on the page; it runs only while masks are mounted.
const FRAME_MS = 140;
const [frame, setFrame] = createSignal(0);
let mounted = 0;
let rafId = 0;
let lastTick = 0;
const reducedMotion = () =>
  typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches;
function tick(now: number) {
  if (now - lastTick >= FRAME_MS) {
    lastTick = now;
    setFrame((f) => f + 1);
  }
  rafId = requestAnimationFrame(tick);
}
function retainClock() {
  if (mounted++ === 0 && !reducedMotion()) rafId = requestAnimationFrame(tick);
}
function releaseClock() {
  if (--mounted === 0) cancelAnimationFrame(rafId);
}

/** The number with every digit drawn as a dot glyph; "+", spaces and "@s.whatsapp.net" stay. */
export function maskPhone(value: string): string {
  const seed = seedOf(digitsOf(value));
  let index = 0;
  return value.replace(/\d/g, () => glyph(seed, index++, 0));
}

/** The number as plain text: revealed if it was revealed anywhere, masked otherwise. */
export function phoneText(value: string): string {
  return revealed().has(digitsOf(value)) ? value : maskPhone(value);
}

/**
 * A phone number or JID drawn as animated ASCII dots; clicking it reveals the number and clicking
 * again hides it. Revealing applies to every place showing the same digits (phone and JID).
 */
export function MaskedPhone(props: { value: string }) {
  const key = () => digitsOf(props.value);
  const shown = () => revealed().has(key());
  const seed = createMemo(() => seedOf(key()));
  /** Each character with its digit position, or -1 for characters that are never masked. */
  const chars = createMemo(() => {
    let index = 0;
    return [...props.value].map((ch) => ({ ch, digit: /\d/.test(ch) ? index++ : -1 }));
  });
  /** Digits resolved so far while the reveal "decodes" left to right; null when not decoding. */
  const [decoded, setDecoded] = createSignal<number | null>(null);
  let decodeRaf = 0;

  retainClock();
  onCleanup(() => {
    releaseClock();
    cancelAnimationFrame(decodeRaf);
  });

  const decode = () => {
    if (reducedMotion()) return;
    const total = key().length;
    const start = performance.now();
    const step = (now: number) => {
      const done = Math.floor((now - start) / 28);
      if (done >= total) return setDecoded(null);
      setDecoded(done);
      decodeRaf = requestAnimationFrame(step);
    };
    setDecoded(0);
    decodeRaf = requestAnimationFrame(step);
  };

  const toggle = (e: MouseEvent) => {
    // Rows around the number select, open or check things on click.
    e.stopPropagation();
    const next = new Set(revealed());
    if (shown()) next.delete(key());
    else {
      next.add(key());
      decode();
    }
    setRevealed(next);
  };

  const showDigit = (digit: number) => {
    if (!shown()) return false;
    const d = decoded();
    return d === null || digit < d;
  };

  return (
    <Show when={key()} fallback={props.value}>
      <button
        type="button"
        aria-label={shown() ? undefined : 'Hidden phone number, show it'}
        aria-pressed={shown() ? 'true' : 'false'}
        title={shown() ? 'Click to hide' : 'Click to reveal'}
        class="outline-none focus-visible:ring-2 focus-visible:ring-[#00a884]/60"
        // Inline style: the global `button` rule would otherwise give it a background, border and size.
        style={{
          display: 'inline',
          font: 'inherit',
          color: 'inherit',
          'letter-spacing': 'inherit',
          'font-variant-numeric': 'tabular-nums',
          background: 'none',
          border: 'none',
          padding: '0',
          margin: '0',
          'border-radius': '3px',
          'white-space': 'nowrap'
        }}
        onClick={toggle}
      >
        <For each={chars()}>
          {(c) =>
            c.digit < 0 ? (
              c.ch
            ) : (
              // Fixed 1ch cells: dots and digits take the same width, so revealing never shifts text.
              <span
                class="inline-block w-[1ch] text-center"
                aria-hidden={shown() ? undefined : 'true'}
              >
                {showDigit(c.digit) ? c.ch : glyph(seed(), c.digit, frame())}
              </span>
            )
          }
        </For>
      </button>
    </Show>
  );
}
