import { createMemo, createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Popover } from '@kobalte/core/popover';
import { normalizeHeaderKey } from '../import/spreadsheet';
import { Trash2 } from '../../icons';

/** A variable a template can use, as the palette and the fix-up popover offer it. */
export interface TemplateVariable {
  /** Normalized key, the form `{key}` is written in. */
  key: string;
  /** What it fills in, in plain words. */
  hint: string;
  group: 'Contact' | 'Sender' | 'Imported';
  /** Its value for the first recipient (or sender), when known and safe to show. */
  example?: string;
}

/** One `{token}` (or legacy `{{token}}`) in a template, with its offsets in the text. */
export interface TemplateToken {
  start: number;
  end: number;
  raw: string;
  key: string;
  double: boolean;
}

const TOKEN_RE = /\{\{\s*([^{}\n]+?)\s*\}\}|\{\s*([^{}\n]+?)\s*\}/g;

export function scanTokens(text: string): TemplateToken[] {
  const tokens: TemplateToken[] = [];
  for (const m of text.matchAll(TOKEN_RE)) {
    const raw = (m[1] ?? m[2]).trim();
    tokens.push({
      start: m.index,
      end: m.index + m[0].length,
      raw,
      key: normalizeHeaderKey(raw),
      double: m[1] !== undefined
    });
  }
  return tokens;
}

/** Edit distance, to offer the closest variables first when fixing an unknown one. */
function distance(a: string, b: string): number {
  const row = Array.from({ length: b.length + 1 }, (_, j) => j);
  for (let i = 1; i <= a.length; i++) {
    let diagonal = row[0];
    row[0] = i;
    for (let j = 1; j <= b.length; j++) {
      const above = row[j];
      row[j] = Math.min(row[j] + 1, row[j - 1] + 1, diagonal + (a[i - 1] === b[j - 1] ? 0 : 1));
      diagonal = above;
    }
  }
  return row[b.length];
}

/** The text with every token of `key` replaced by `replacement` ('' removes it). */
function rewriteTokens(text: string, key: string, replacement: string): string {
  let out = text;
  for (const t of scanTokens(text).reverse()) {
    if (t.key !== key) continue;
    let start = t.start;
    const after = out[t.end] ?? '';
    // A removed word takes one neighbouring space with it, so no double space or " ." is left.
    if (!replacement && out[start - 1] === ' ' && (after === '' || /[\s.,!?;:)]/.test(after))) {
      start -= 1;
    }
    out = out.slice(0, start) + replacement + out.slice(t.end);
  }
  return out;
}

type Fixing = {
  key: string;
  raw: string;
  /** What the popover hangs from: the line box of the token under the pointer or caret. */
  anchor: () => DOMRect | undefined;
  /** Both leave focus in the message; with `caret`, Tab moves it into the card. */
  via: 'hover' | 'caret';
  /** Identifies the anchor, so moving within it does not reopen the card. */
  id: string;
};

const OPEN_DELAY_MS = 250;
const CLOSE_DELAY_MS = 200;

/** Order of the other choices in the fix card: imported columns are the usual fix. */
const GROUP_ORDER: Record<TemplateVariable['group'], number> = {
  Imported: 0,
  Contact: 1,
  Sender: 2
};

/**
 * The message textarea with its variables marked in place: known ones tinted, unknown ones with
 * a wavy warning underline. Hovering an unknown one, or putting the caret in it, opens a card to
 * replace, rename or remove it; from the caret, Tab moves focus into the card.
 *
 * The marks live in a mirror behind a transparent textarea: same box, font and wrapping, so each
 * mark sits under its own text, and the mirror scrolls with the field.
 */
export default function TemplateField(props: {
  id: string;
  value: string;
  onChange: (text: string) => void;
  onKeyDown?: (e: KeyboardEvent) => void;
  variables: TemplateVariable[];
  /** Keys that render but are not offered as replacements (aliases such as `phone_number`). */
  alsoKnown?: string[];
  placeholder?: string;
  /** Composer tools drawn over the bottom-right corner of the field. */
  children?: JSX.Element;
}) {
  let field: HTMLTextAreaElement | undefined;
  let mirror: HTMLDivElement | undefined;
  let openTimer: ReturnType<typeof setTimeout> | undefined;
  let closeTimer: ReturnType<typeof setTimeout> | undefined;
  let card: HTMLDivElement | undefined;

  const known = createMemo(
    () => new Set([...props.variables.map((v) => v.key), ...(props.alsoKnown ?? [])])
  );
  const tokens = createMemo(() => scanTokens(props.value));
  const isUnknown = (t: TemplateToken) => t.key !== '' && !known().has(t.key);
  /** Unknown variables in order of first use, with how often each appears. */
  const unknown = createMemo(() => {
    const seen = new Map<string, { key: string; raw: string; count: number }>();
    for (const t of tokens()) {
      if (!isUnknown(t)) continue;
      const entry = seen.get(t.key);
      if (entry) entry.count += 1;
      else seen.set(t.key, { key: t.key, raw: t.raw, count: 1 });
    }
    return [...seen.values()];
  });

  /** Plain runs and tokens, in text order, for the mirror. */
  const segments = createMemo(() => {
    const text = props.value;
    const parts: { text: string; token?: TemplateToken; index: number }[] = [];
    let at = 0;
    tokens().forEach((t, index) => {
      if (t.start > at) parts.push({ text: text.slice(at, t.start), index: -1 });
      parts.push({ text: text.slice(t.start, t.end), token: t, index });
      at = t.end;
    });
    if (at < text.length) parts.push({ text: text.slice(at), index: -1 });
    return parts;
  });

  const [fixing, setFixing] = createSignal<Fixing | null>(null);
  /** Focus is in the card (the user tabbed in from the caret). */
  const [inCard, setInCard] = createSignal(false);
  const fixingEntry = () => {
    const f = fixing();
    return f ? unknown().find((u) => u.key === f.key) : undefined;
  };

  const tokenSpan = (index: number) =>
    mirror?.querySelector<HTMLElement>(`[data-token="${index}"]`) ?? null;

  const clearTimers = () => {
    clearTimeout(openTimer);
    clearTimeout(closeTimer);
  };
  const close = () => {
    clearTimers();
    setFixing(null);
    setInCard(false);
  };
  const scheduleClose = () => {
    clearTimeout(openTimer);
    clearTimeout(closeTimer);
    closeTimer = setTimeout(() => setFixing(null), CLOSE_DELAY_MS);
  };

  /** The unknown token under a point, with the line box the point is in. */
  const hit = (x: number, y: number) => {
    const list = tokens();
    for (let index = 0; index < list.length; index++) {
      if (!isUnknown(list[index])) continue;
      const rects = tokenSpan(index)?.getClientRects() ?? [];
      for (let line = 0; line < rects.length; line++) {
        const r = rects[line];
        if (x >= r.left && x <= r.right && y >= r.top && y <= r.bottom) {
          return { token: list[index], index, line };
        }
      }
    }
    return null;
  };

  const show = (token: TemplateToken, index: number, line: number, via: 'hover' | 'caret') => {
    const id = `${index}:${line}`;
    const current = fixing();
    if (current?.id === id) return;
    setFixing({
      key: token.key,
      raw: token.raw,
      anchor: () => tokenSpan(index)?.getClientRects()[line],
      via,
      id
    });
  };

  const onPointerMove = (e: PointerEvent) => {
    if (e.pointerType === 'touch') return;
    const found = hit(e.clientX, e.clientY);
    if (!found) {
      clearTimeout(openTimer);
      if (fixing()?.via === 'hover') scheduleClose();
      return;
    }
    clearTimeout(closeTimer);
    clearTimeout(openTimer);
    // Moving from one marked variable to the next swaps the card at once.
    const delay = fixing() ? 0 : OPEN_DELAY_MS;
    openTimer = setTimeout(() => show(found.token, found.index, found.line, 'hover'), delay);
  };

  /** Caret inside an unknown variable (a tap, a click or arrow keys): show its card. */
  const checkCaret = () => {
    if (!field || field.selectionStart !== field.selectionEnd) return;
    const at = field.selectionStart;
    const list = tokens();
    const index = list.findIndex((t) => at > t.start && at < t.end && isUnknown(t));
    if (index < 0) {
      if (fixing()?.via === 'caret') close();
      return;
    }
    show(list[index], index, 0, 'caret');
  };

  /** Tab while the caret card is up moves focus into it; Escape or a choice brings it back. */
  const focusCard = () => {
    setInCard(true);
    card?.querySelector<HTMLElement>('button')?.focus();
  };

  const apply = (text: string) => {
    close();
    props.onChange(text);
    field?.focus();
  };

  return (
    <>
      <div class="relative w-full">
        {/* The mirror: same box and text metrics as the textarea, text invisible, marks visible. */}
        <div
          ref={(el) => (mirror = el)}
          aria-hidden="true"
          class="absolute inset-0 overflow-hidden rounded-xl border border-transparent bg-bg p-3.5 pb-12 font-sans text-sm leading-relaxed whitespace-pre-wrap text-transparent [overflow-wrap:break-word] [scrollbar-gutter:stable] pointer-events-none select-none"
        >
          <For each={segments()}>
            {(part) =>
              part.token ? (
                <span
                  data-token={part.index}
                  class={
                    isUnknown(part.token)
                      ? 'template-token-unknown rounded-[3px]'
                      : 'template-token rounded-[3px]'
                  }
                >
                  {part.text}
                </span>
              ) : (
                part.text
              )
            }
          </For>
          {/* Keeps a trailing newline's empty line, as the textarea shows it. */}
          {'\u200b'}
        </div>
        <textarea
          ref={(el) => (field = el)}
          id={props.id}
          class="relative block w-full h-56 min-h-40 bg-transparent border border-border-light rounded-xl p-3.5 pb-12 text-sm text-text-main focus:outline-none focus:border-accent font-sans leading-relaxed whitespace-pre-wrap [overflow-wrap:break-word] [scrollbar-gutter:stable] resize-y transition-colors"
          value={props.value}
          aria-label="Message template"
          aria-describedby={unknown().length > 0 ? `${props.id}-unknown` : undefined}
          placeholder={props.placeholder}
          onInput={(e) => {
            if (fixing()) close();
            props.onChange(e.currentTarget.value);
          }}
          onScroll={(e) => {
            if (mirror) mirror.scrollTop = e.currentTarget.scrollTop;
          }}
          onPointerMove={onPointerMove}
          onPointerLeave={() => {
            clearTimeout(openTimer);
            if (fixing()?.via === 'hover') scheduleClose();
          }}
          onClick={checkCaret}
          onKeyUp={(e) => {
            if (/^(Arrow|Home|End|Page)/.test(e.key)) checkCaret();
          }}
          onKeyDown={(e) => {
            if (e.key === 'Tab' && !e.shiftKey && fixing()?.via === 'caret') {
              e.preventDefault();
              focusCard();
              return;
            }
            props.onKeyDown?.(e);
          }}
        />
        {props.children}
      </div>

      {/* Marks are visual only: screen readers get the same facts as the field's description. */}
      <Show when={unknown().length > 0}>
        <span id={`${props.id}-unknown`} class="sr-only">
          {unknown().length === 1 ? '1 variable does not' : `${unknown().length} variables do not`}{' '}
          match a contact, sender or imported field and will be sent as typed:{' '}
          {unknown()
            .map((u) => `{${u.raw}}`)
            .join(', ')}
          . Move the caret into one and press Tab to replace, rename or remove it.
        </span>
      </Show>

      <Popover
        open={fixing() !== null && fixingEntry() !== undefined}
        onOpenChange={(open) => {
          if (!open) close();
        }}
        getAnchorRect={() => fixing()?.anchor()}
        placement="bottom-start"
        gutter={6}
      >
        <Popover.Portal>
          <Popover.Content
            class="z-50 w-80 max-w-[calc(100vw-24px)] rounded-xl border border-border-light bg-card shadow-dropdown outline-none animate-popover"
            onPointerEnter={() => clearTimeout(closeTimer)}
            onPointerLeave={() => {
              if (fixing()?.via === 'hover') scheduleClose();
            }}
            onOpenAutoFocus={(e: Event) => {
              // The card never takes focus by itself: the user keeps typing until they Tab in.
              e.preventDefault();
            }}
            onEscapeKeyDown={() => {
              // Escape from inside the card goes back to the caret it was opened from.
              if (inCard()) requestAnimationFrame(() => field?.focus());
            }}
            onCloseAutoFocus={(e: Event) => e.preventDefault()}
          >
            <div ref={(el) => (card = el)}>
              <Show when={fixingEntry()}>
                {(entry) => (
                  <FixCard
                    raw={entry().raw}
                    keyName={entry().key}
                    count={entry().count}
                    variables={props.variables}
                    tabHint={fixing()?.via === 'caret' && !inCard()}
                    onReplace={(key) => apply(rewriteTokens(props.value, entry().key, `{${key}}`))}
                    onRemove={() => apply(rewriteTokens(props.value, entry().key, ''))}
                  />
                )}
              </Show>
            </div>
          </Popover.Content>
        </Popover.Portal>
      </Popover>
    </>
  );
}

/** What an unknown variable is, and the ways to fix it: a variable, a new name, or removal. */
function FixCard(props: {
  raw: string;
  keyName: string;
  count: number;
  variables: TemplateVariable[];
  /** Show how to reach the card from the keyboard (it opened from the caret). */
  tabHint: boolean;
  onReplace: (key: string) => void;
  onRemove: () => void;
}) {
  // Starts from the variable's own name, and again whenever the card switches to another one.
  const [name, setName] = createSignal(() => props.keyName);
  const target = () => normalizeHeaderKey(name());
  const canRename = () => target() !== '' && target() !== props.keyName;
  const all = () => (props.count > 1 ? ` all ${props.count}` : '');

  /** Likely typo fixes: a couple of edits away (a swapped pair counts as two), or one name
   *  containing the other. */
  const isClose = (key: string) => {
    const n = props.keyName.length;
    const allowed = Math.max(n >= 5 ? 2 : 1, Math.floor(n / 3));
    return (
      distance(props.keyName, key) <= allowed ||
      (key.length >= 3 && (key.includes(props.keyName) || props.keyName.includes(key)))
    );
  };
  /** Close matches first, then the rest with imported columns (the usual fix) leading. */
  const choices = createMemo(() => {
    const close: TemplateVariable[] = [];
    const rest: TemplateVariable[] = [];
    for (const v of props.variables) (isClose(v.key) ? close : rest).push(v);
    rest.sort((a, b) => GROUP_ORDER[a.group] - GROUP_ORDER[b.group]);
    return { close, rest };
  });
  const choice = (v: TemplateVariable, close: boolean) => (
    <button
      type="button"
      class={[
        'h-7 px-2 rounded-md border font-mono text-[11.5px] outline-none focus-visible:ring-2 focus-visible:ring-accent/70',
        close
          ? 'border-accent/50 bg-accent/10 text-accent hover:bg-accent/20'
          : 'border-border-light bg-panel text-text-secondary hover:border-accent/60 hover:text-accent'
      ]}
      title={v.example ? `${v.hint}: ${v.example}` : v.hint}
      aria-label={`Replace${all()} with {${v.key}}, ${v.hint}`}
      onClick={() => props.onReplace(v.key)}
    >
      {`{${v.key}}`}
    </button>
  );

  return (
    <div class="p-3.5 space-y-3">
      <div class="space-y-1">
        <Popover.Title class="m-0 text-[13px] font-semibold text-text-main flex items-center gap-1.5">
          <span class="font-mono text-warning">{`{${props.raw}}`}</span>
          <span>isn't a variable</span>
        </Popover.Title>
        <Popover.Description class="m-0 text-xs leading-relaxed text-text-muted">
          No contact, sender or imported field is called{' '}
          <code class="font-mono text-text-secondary">{props.keyName}</code>, so recipients get it
          exactly as typed{props.count > 1 ? `. It appears ${props.count} times.` : '.'}
        </Popover.Description>
      </div>

      <Show when={choices().close.length > 0}>
        <div class="space-y-1.5">
          <span class="block text-[11px] font-semibold text-text-secondary">Did you mean</span>
          <div class="flex flex-wrap gap-1 p-px">
            <For each={choices().close}>{(v) => choice(v, true)}</For>
          </div>
        </div>
      </Show>
      <div class="space-y-1.5">
        <span class="block text-[11px] font-semibold text-text-secondary">
          {choices().close.length > 0 ? 'Or replace with' : 'Replace with'}
        </span>
        <div class="flex flex-wrap gap-1 max-h-28 overflow-y-auto p-px">
          <For each={choices().rest}>{(v) => choice(v, false)}</For>
        </div>
      </div>

      <form
        class="space-y-1.5"
        onSubmit={(e) => {
          e.preventDefault();
          if (canRename()) props.onReplace(target());
        }}
      >
        <label
          for="template-fix-rename"
          class="block text-[11px] font-semibold text-text-secondary"
        >
          Rename{all()}
        </label>
        <div class="flex items-center gap-1.5">
          <div class="flex-1 min-w-0 flex items-center h-8 rounded-md border border-border-light bg-bg px-2 font-mono text-xs text-text-muted focus-within:border-accent">
            <span aria-hidden="true">{'{'}</span>
            <input
              id="template-fix-rename"
              type="text"
              autocomplete="off"
              spellcheck="false"
              class="flex-1 min-w-0 bg-transparent px-0.5 text-text-main outline-none"
              value={name()}
              onInput={(e) => setName(e.currentTarget.value)}
            />
            <span aria-hidden="true">{'}'}</span>
          </div>
          <button
            type="submit"
            class="h-8 px-3 rounded-md text-xs font-medium bg-accent/15 text-accent border border-accent/40 hover:bg-accent/25 disabled:opacity-50 disabled:cursor-not-allowed outline-none focus-visible:ring-2 focus-visible:ring-accent/70"
            disabled={!canRename()}
          >
            Rename
          </button>
        </div>
        <Show when={canRename() && target() !== name().trim()}>
          <span class="block text-[11px] text-text-muted">
            Saved as <code class="font-mono text-text-secondary">{`{${target()}}`}</code>
          </span>
        </Show>
      </form>

      <div class="pt-2.5 border-t border-border-light flex items-center justify-between gap-2">
        <button
          type="button"
          class="h-8 px-2.5 -ml-1 rounded-md text-xs font-medium text-danger hover:bg-danger/10 inline-flex items-center gap-1.5 outline-none focus-visible:ring-2 focus-visible:ring-danger/70"
          onClick={() => props.onRemove()}
        >
          <Trash2 size={13} aria-hidden="true" />
          Remove from message{props.count > 1 ? ` (${props.count})` : ''}
        </button>
        <Show when={props.tabHint}>
          <span class="text-[11px] text-text-muted">
            <kbd class="font-sans">Tab</kbd> to choose
          </span>
        </Show>
      </div>
    </div>
  );
}
