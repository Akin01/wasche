import { createMemo, createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Popover } from '@kobalte/core/popover';
import { normalizeHeaderKey } from '../import/spreadsheet';
import { Pencil, Search, Trash2 } from '../../icons';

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

/**
 * A caution about a known variable, shown on the variable itself: dotted underline, and a card
 * on hover or caret. Used where a variable can come out empty, e.g. `{sender_name}` for a sender
 * without a WhatsApp profile name.
 */
export interface TemplateNote {
  /** Follows the variable in the card title, e.g. "may be empty". */
  title: string;
  /** Why, in plain words. */
  detail: string;
  /** A variable to offer instead, which every use is replaced with. */
  replaceWith?: TemplateVariable;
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
 * a wavy warning underline, and ones with a note (`notes`) with a dotted one. Hovering a marked
 * variable, or putting the caret in it, opens a card: replace, rename or remove an unknown one,
 * or read the note and take its suggested replacement. From the caret, Tab moves focus into it.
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
  /** Cautions about known variables, by key. */
  notes?: Record<string, TemplateNote>;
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
  /** Focus is in the card (tabbed in from the caret, or clicked into its search). */
  const [inCard, setInCard] = createSignal(false);
  /** Known variables with a note: their mark and card come from the note. */
  const noteFor = (t: TemplateToken) => (isUnknown(t) ? undefined : props.notes?.[t.key]);
  const isFlagged = (t: TemplateToken) => isUnknown(t) || noteFor(t) !== undefined;
  /** Noted variables in order of first use, for the screen reader description. */
  const noted = createMemo(() => {
    const seen = new Map<string, { raw: string; note: TemplateNote }>();
    for (const t of tokens()) {
      const note = noteFor(t);
      if (note && !seen.has(t.key)) seen.set(t.key, { raw: t.raw, note });
    }
    return [...seen.values()];
  });

  /** The open card: the fix card for an unknown variable. */
  const unknownCard = () => {
    const f = fixing();
    return f ? unknown().find((u) => u.key === f.key) : undefined;
  };
  /** The open card: a known variable's note, with how often the variable is used. */
  const noteCard = createMemo(() => {
    const f = fixing();
    const note = f && known().has(f.key) ? props.notes?.[f.key] : undefined;
    if (!f || !note) return undefined;
    const count = tokens().filter((t) => t.key === f.key).length;
    return count > 0 ? { key: f.key, raw: f.raw, count, note } : undefined;
  });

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
    // A card the user is working in stays until they finish or dismiss it.
    if (inCard()) return;
    closeTimer = setTimeout(() => setFixing(null), CLOSE_DELAY_MS);
  };

  /** The unknown token under a point, with the line box the point is in. */
  const hit = (x: number, y: number) => {
    const list = tokens();
    for (let index = 0; index < list.length; index++) {
      if (!isFlagged(list[index])) continue;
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
    const index = list.findIndex((t) => at > t.start && at < t.end && isFlagged(t));
    if (index < 0) {
      if (fixing()?.via === 'caret') close();
      return;
    }
    show(list[index], index, 0, 'caret');
  };

  /** Tab while the caret card is up moves focus into it; Escape or a choice brings it back. */
  const focusCard = () => {
    setInCard(true);
    card?.querySelector<HTMLElement>('input, button')?.focus();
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
                      : noteFor(part.token)
                        ? 'template-token template-token-noted rounded-[3px]'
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
          aria-describedby={
            unknown().length > 0 || noted().length > 0 ? `${props.id}-marks` : undefined
          }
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
      <Show when={unknown().length > 0 || noted().length > 0}>
        <span id={`${props.id}-marks`} class="sr-only">
          <Show when={unknown().length > 0}>
            {unknown().length === 1
              ? '1 variable does not'
              : `${unknown().length} variables do not`}{' '}
            match a contact, sender or imported field and will be sent as typed:{' '}
            {unknown()
              .map((u) => `{${u.raw}}`)
              .join(', ')}
            .{' '}
          </Show>
          <For each={noted()}>{(n) => `{${n.raw}} ${n.note.title}: ${n.note.detail} `}</For>
          Move the caret into a marked variable and press Tab to fix it.
        </span>
      </Show>

      <Popover
        open={unknownCard() !== undefined || noteCard() !== undefined}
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
            <div ref={(el) => (card = el)} onFocusIn={() => setInCard(true)}>
              <Show when={unknownCard()}>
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
              <Show when={noteCard()}>
                {(entry) => (
                  <NoteCard
                    raw={entry().raw}
                    count={entry().count}
                    note={entry().note}
                    tabHint={fixing()?.via === 'caret' && !inCard()}
                    onReplace={(key) => apply(rewriteTokens(props.value, entry().key, `{${key}}`))}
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

/** One row of the fix card's list: a variable to replace with, or a new name to rename to. */
type FixOption =
  | { kind: 'variable'; v: TemplateVariable; suggested: boolean }
  | { kind: 'rename'; key: string };

const LIST_ID = 'template-fix-options';
const optionId = (i: number) => `template-fix-option-${i}`;

/**
 * What an unknown variable is, and how to fix it. One search field drives a list: likely fixes
 * first, then every other variable, and a "Rename to" row once the typed name is new. Arrow keys
 * move through the list and Enter applies; every fix changes all uses of the variable.
 */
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
  const [query, setQuery] = createSignal('');
  const typed = () => normalizeHeaderKey(query());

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

  /** Suggested fixes first, then the rest with imported columns (the usual fix) leading. */
  const options = createMemo((): FixOption[] => {
    const find = typed();
    const text = query().trim().toLowerCase();
    const suggested: TemplateVariable[] = [];
    const rest: TemplateVariable[] = [];
    for (const v of props.variables) {
      const matches =
        !find || v.key.includes(find) || (text !== '' && !!v.example?.toLowerCase().includes(text));
      if (matches) (isClose(v.key) ? suggested : rest).push(v);
    }
    rest.sort((a, b) => GROUP_ORDER[a.group] - GROUP_ORDER[b.group]);
    const list: FixOption[] = [
      ...suggested.map((v) => ({ kind: 'variable' as const, v, suggested: true })),
      ...rest.map((v) => ({ kind: 'variable' as const, v, suggested: false }))
    ];
    if (find && find !== props.keyName && !props.variables.some((v) => v.key === find)) {
      list.push({ kind: 'rename', key: find });
    }
    return list;
  });

  // Back to the first row whenever the list changes.
  const [active, setActive] = createSignal(() => (options(), 0));
  const activeIndex = () => Math.min(active(), options().length - 1);

  const pick = (option: FixOption) =>
    props.onReplace(option.kind === 'variable' ? option.v.key : option.key);

  const move = (step: number) => {
    const count = options().length;
    if (count === 0) return;
    const next = (activeIndex() + step + count) % count;
    setActive(next);
    requestAnimationFrame(() =>
      document.getElementById(optionId(next))?.scrollIntoView({ block: 'nearest' })
    );
  };

  return (
    <div class="flex flex-col">
      <div class="px-3.5 pt-3 pb-2.5 space-y-0.5">
        <Popover.Title class="m-0 flex items-baseline gap-1.5 text-[13px] font-semibold text-text-main">
          <span class="font-mono text-warning">{`{${props.raw}}`}</span>
          <span>isn't a variable</span>
        </Popover.Title>
        <Popover.Description class="m-0 text-xs leading-relaxed text-text-muted">
          Recipients get it exactly as typed.
          {props.count > 1 ? ` Used ${props.count} times; a fix changes all of them.` : ''}
        </Popover.Description>
      </div>

      <div class="px-2.5 pb-1.5">
        <div class="flex h-8 items-center gap-2 rounded-lg border border-border-light bg-bg px-2.5 focus-within:border-accent">
          <Search size={13} class="shrink-0 text-text-muted" aria-hidden="true" />
          <input
            type="text"
            role="combobox"
            aria-label="Find a variable, or type a new name"
            aria-expanded="true"
            aria-controls={LIST_ID}
            aria-activedescendant={options().length > 0 ? optionId(activeIndex()) : undefined}
            aria-autocomplete="list"
            autocomplete="off"
            spellcheck="false"
            placeholder="Find a variable or type a new name"
            class="min-w-0 flex-1 bg-transparent text-xs text-text-main placeholder:text-text-muted outline-none"
            value={query()}
            onInput={(e) => setQuery(e.currentTarget.value)}
            onKeyDown={(e) => {
              if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
                e.preventDefault();
                move(e.key === 'ArrowDown' ? 1 : -1);
              } else if (e.key === 'Enter') {
                e.preventDefault();
                const option = options()[activeIndex()];
                if (option) pick(option);
              }
            }}
          />
        </div>
      </div>

      <div
        id={LIST_ID}
        role="listbox"
        aria-label={`Replace {${props.raw}} with`}
        class="max-h-52 overflow-y-auto px-1.5 pb-1.5"
      >
        <For each={options()}>
          {(option, i) => (
            <div
              id={optionId(i())}
              role="option"
              aria-selected={i() === activeIndex() ? 'true' : 'false'}
              class={[
                'flex h-8 cursor-pointer items-center gap-2 rounded-md px-2 text-xs',
                i() === activeIndex() ? 'bg-surface-hover' : ''
              ]}
              onPointerMove={() => setActive(i())}
              onClick={() => pick(option)}
            >
              {option.kind === 'rename' ? (
                <>
                  <Pencil size={13} class="shrink-0 text-accent" aria-hidden="true" />
                  <span class="min-w-0 truncate text-text-main">
                    Rename to <span class="font-mono text-accent">{`{${option.key}}`}</span>
                  </span>
                </>
              ) : (
                <>
                  <span
                    class={[
                      'shrink-0 font-mono text-[11.5px]',
                      option.suggested ? 'text-accent' : 'text-text-main'
                    ]}
                  >
                    {`{${option.v.key}}`}
                  </span>
                  <span class="min-w-0 flex-1 truncate text-text-muted">{option.v.example}</span>
                  <span
                    class={[
                      'shrink-0 text-[11px]',
                      option.suggested ? 'text-accent' : 'text-text-muted'
                    ]}
                  >
                    {option.suggested ? 'Did you mean' : option.v.group}
                  </span>
                </>
              )}
            </div>
          )}
        </For>
        <Show when={options().length === 0}>
          <p class="m-0 px-2 py-2 text-xs text-text-muted">
            No other variable matches. Type a different name to rename it.
          </p>
        </Show>
      </div>

      <div class="flex items-center justify-between gap-2 border-t border-border-light px-2 py-1.5">
        <button
          type="button"
          class="h-7 px-2 rounded-md border-transparent bg-transparent text-xs font-medium text-danger hover:bg-danger/10 hover:border-transparent inline-flex items-center gap-1.5 outline-none focus-visible:ring-2 focus-visible:ring-danger/70"
          onClick={() => props.onRemove()}
        >
          <Trash2 size={13} aria-hidden="true" />
          {props.count > 1 ? `Remove all ${props.count}` : 'Remove from message'}
        </button>
        <span class="pr-1.5 text-[11px] text-text-muted">
          {props.tabHint ? 'Tab to fix' : '↑↓ choose, Enter apply'}
        </span>
      </div>
    </div>
  );
}

/** A known variable's note, with its suggested replacement when it has one. */
function NoteCard(props: {
  raw: string;
  count: number;
  note: TemplateNote;
  /** Show how to reach the card from the keyboard (it opened from the caret). */
  tabHint: boolean;
  onReplace: (key: string) => void;
}) {
  return (
    <div class="flex flex-col">
      <div class="px-3.5 pt-3 pb-2.5 space-y-0.5">
        <Popover.Title class="m-0 flex items-baseline gap-1.5 text-[13px] font-semibold text-text-main">
          <span class="font-mono text-accent">{`{${props.raw}}`}</span>
          <span>{props.note.title}</span>
        </Popover.Title>
        <Popover.Description class="m-0 text-xs leading-relaxed text-text-muted">
          {props.note.detail}
        </Popover.Description>
      </div>
      <Show when={props.note.replaceWith}>
        {(v) => (
          <div class="px-1.5 pb-1.5">
            <button
              type="button"
              class="flex h-8 w-full items-center gap-2 rounded-md border-transparent bg-transparent px-2 text-xs font-normal text-text-main hover:bg-surface-hover hover:border-transparent focus-visible:bg-surface-hover outline-none"
              onClick={() => props.onReplace(v().key)}
            >
              <span class="shrink-0">Use</span>
              <span class="shrink-0 font-mono text-[11.5px] text-accent">{`{${v().key}}`}</span>
              <span class="min-w-0 flex-1 truncate text-left text-text-muted">{v().example}</span>
              <span class="shrink-0 text-[11px] text-text-muted">
                {props.count > 1 ? `Replace all ${props.count}` : 'Replace'}
              </span>
            </button>
          </div>
        )}
      </Show>
      <Show when={props.tabHint}>
        <div class="border-t border-border-light px-3.5 py-1.5 text-right text-[11px] text-text-muted">
          Tab to choose
        </div>
      </Show>
    </div>
  );
}
