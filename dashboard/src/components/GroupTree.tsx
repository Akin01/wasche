import { createSignal, onSettled, Show, For } from 'solid-js';
import { Popover } from '@kobalte/core/popover';
import type { ContactGroup } from './types';
import {
  createContactGroup,
  deleteContactGroup,
  renameContactGroup,
  setContactGroupColor
} from './store';
import { GROUP_PALETTE, autoGroupColor, groupColor } from './groups';
import ColorPicker from './ColorPicker';
import {
  Check,
  ChevronDown,
  Palette,
  PanelLeftClose,
  Pencil,
  Plus,
  Trash2,
  Users,
  X
} from '../icons';

const OPEN_STORAGE_KEY = 'wasche_group_tree_open';
const ROOT_KEY = 'all';
const groupKey = (id: number) => `g:${id}`;

function readOpenState(): boolean {
  try {
    return localStorage.getItem(OPEN_STORAGE_KEY) !== '0';
  } catch {
    return true;
  }
}

const ICON_BTN_CLASS = 'icon-btn w-8 h-8 sm:w-6 sm:h-6 shrink-0 rounded-md text-text-main';
const SWATCH_CLASS =
  'w-7 h-7 p-0 rounded-full border-none  outline-none   justify-center text-bg  hover:scale-110 focus-visible:ring-2 focus-visible:ring-white/80 focus-visible:ring-offset-2 focus-visible:ring-offset-card disabled:opacity-60 disabled:hover:scale-100';
const SWATCH_CHOSEN_CLASS = 'ring-2 ring-white/90 ring-offset-2 ring-offset-card';
const OPTION_ROW_CLASS =
  'w-full h-8 px-2     text-xs font-normal  bg-transparent hover:bg-surface border-none  outline-none focus-visible:ring-2 focus-visible:ring-accent/70';
/** Marks the "custom color" option until one is chosen. */
const RAINBOW =
  'conic-gradient(#f15c6d, #ffbc38, #facc15, #06cf9c, #38bdf8, #a78bfa, #f472b6, #f15c6d)';

/**
 * Ref that focuses the field, and selects its text with `select`, once it is on the page: a ref
 * runs before the element is attached.
 */
function focusOnSettle(select: boolean) {
  let el: HTMLInputElement | undefined;
  onSettled(() => {
    el?.focus();
    if (select) el?.select();
  });
  return (next: HTMLInputElement) => {
    el = next;
  };
}

/** Wraps Tab / Shift+Tab inside a popover (Kobalte's non-modal popover does not trap focus). */
function keepTabInside(e: KeyboardEvent & { currentTarget: HTMLElement }) {
  if (e.key !== 'Tab') return;
  const items = [
    ...e.currentTarget.querySelectorAll<HTMLElement>(
      'button:not([disabled]), input:not([disabled])'
    )
  ];
  if (items.length === 0) return;
  const first = items[0];
  const last = items[items.length - 1];
  if (e.shiftKey && document.activeElement === first) {
    e.preventDefault();
    last.focus();
  } else if (!e.shiftKey && document.activeElement === last) {
    e.preventDefault();
    first.focus();
  }
}

/**
 * Contact groups as a two-level tree: "All contacts" at the root, each group a leaf.
 * Implements the WAI-ARIA tree pattern (roving tabindex, arrow keys, Home/End).
 * With `manageable`, groups can be created, renamed, recolored and deleted in place.
 */
export default function GroupTree(props: {
  groups: ContactGroup[];
  selectedId: number | null;
  onSelect: (id: number | null) => void;
  totalCount: number;
  manageable?: boolean;
  emptyHint?: string;
  /** Shows a collapse button in the header that calls this. */
  onCollapse?: () => void;
}) {
  const [open, setOpen] = createSignal(readOpenState());
  const [focusKey, setFocusKey] = createSignal<string | null>(null);
  const [creating, setCreating] = createSignal(false);
  const [newName, setNewName] = createSignal('');
  const [renamingId, setRenamingId] = createSignal<number | null>(null);
  const [renameValue, setRenameValue] = createSignal('');
  const [confirmDeleteId, setConfirmDeleteId] = createSignal<number | null>(null);
  const [colorPickId, setColorPickId] = createSignal<number | null>(null);
  /** The custom color picker is open inside the color popover. */
  const [customOpen, setCustomOpen] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  let treeRef: HTMLUListElement | undefined;

  /** The one item that is reachable with Tab: the last focused item, else the selection. */
  const tabStop = () => {
    const key = focusKey();
    const visible = visibleKeys();
    if (key && visible.includes(key)) return key;
    const selected = props.selectedId === null ? ROOT_KEY : groupKey(props.selectedId);
    return visible.includes(selected) ? selected : ROOT_KEY;
  };

  const visibleKeys = () =>
    open() ? [ROOT_KEY, ...props.groups.map((g) => groupKey(g.id))] : [ROOT_KEY];

  const setOpenPersisted = (value: boolean) => {
    setOpen(value);
    try {
      localStorage.setItem(OPEN_STORAGE_KEY, value ? '1' : '0');
    } catch {}
  };

  const focusItem = (key: string) => {
    setFocusKey(key);
    treeRef?.querySelector<HTMLElement>(`[data-key="${key}"]`)?.focus();
  };

  const selectKey = (key: string) => {
    if (key === ROOT_KEY) props.onSelect(null);
    else props.onSelect(Number(key.slice(2)));
  };

  const handleKeyDown = (e: KeyboardEvent, key: string) => {
    const keys = visibleKeys();
    const idx = keys.indexOf(key);
    switch (e.key) {
      case 'ArrowDown':
        if (idx < keys.length - 1) focusItem(keys[idx + 1]);
        break;
      case 'ArrowUp':
        if (idx > 0) focusItem(keys[idx - 1]);
        break;
      case 'Home':
        focusItem(keys[0]);
        break;
      case 'End':
        focusItem(keys[keys.length - 1]);
        break;
      case 'ArrowRight':
        if (key !== ROOT_KEY) return;
        if (!open()) setOpenPersisted(true);
        else if (props.groups.length > 0) focusItem(groupKey(props.groups[0].id));
        break;
      case 'ArrowLeft':
        if (key === ROOT_KEY) setOpenPersisted(false);
        else focusItem(ROOT_KEY);
        break;
      case 'Enter':
      case ' ':
        selectKey(key);
        break;
      case 'F2':
        if (!props.manageable || key === ROOT_KEY) return;
        startRename(props.groups.find((g) => groupKey(g.id) === key));
        break;
      case 'Delete':
        if (!props.manageable || key === ROOT_KEY) return;
        openDeleteConfirm(Number(key.slice(2)));
        break;
      case 'c':
      case 'C':
        if (!props.manageable || key === ROOT_KEY || e.ctrlKey || e.metaKey || e.altKey) return;
        openColorPicker(Number(key.slice(2)));
        break;
      default:
        return;
    }
    e.preventDefault();
  };

  const startRename = (group: ContactGroup | undefined) => {
    if (!group) return;
    setConfirmDeleteId(null);
    setColorPickId(null);
    setRenameValue(group.name);
    setRenamingId(group.id);
  };

  const submitCreate = async () => {
    const name = newName().trim();
    if (!name || busy()) return;
    setBusy(true);
    const group = await createContactGroup(name);
    setBusy(false);
    if (group) {
      setNewName('');
      setCreating(false);
      setOpenPersisted(true);
    }
  };

  const submitRename = async (group: ContactGroup) => {
    const name = renameValue().trim();
    if (!name || name === group.name) {
      setRenamingId(null);
      return;
    }
    if (busy()) return;
    setBusy(true);
    const ok = await renameContactGroup(group.id, name);
    setBusy(false);
    if (ok) {
      setRenamingId(null);
      focusItem(groupKey(group.id));
    }
  };

  const submitDelete = async (group: ContactGroup) => {
    if (busy()) return;
    setBusy(true);
    const ok = await deleteContactGroup(group.id);
    setBusy(false);
    if (ok) {
      closePopovers(false);
      focusItem(ROOT_KEY);
    }
  };

  /**
   * Moves focus into the open popover, onto its safe starting control ("Keep", or the current
   * color). Two frames: one for the portal to render, one for it to be positioned.
   */
  const focusPopover = () =>
    requestAnimationFrame(() =>
      requestAnimationFrame(() =>
        document.querySelector<HTMLElement>('[data-group-popover] [data-autofocus]')?.focus()
      )
    );

  const openDeleteConfirm = (id: number) => {
    setRenamingId(null);
    setColorPickId(null);
    setConfirmDeleteId(id);
    focusPopover();
  };

  const openColorPicker = (id: number) => {
    setRenamingId(null);
    setConfirmDeleteId(null);
    setColorPickId(id);
    focusPopover();
  };

  /**
   * Closes the delete confirmation or color picker and, unless told otherwise, puts focus back
   * on the row it belongs to (after a frame: the row may just have been re-rendered).
   */
  const closePopovers = (refocus = true) => {
    const id = confirmDeleteId() ?? colorPickId();
    setConfirmDeleteId(null);
    setColorPickId(null);
    setCustomOpen(false);
    if (refocus && id !== null) requestAnimationFrame(() => focusItem(groupKey(id)));
  };

  /** `null` goes back to the automatic color. */
  const submitColor = async (group: ContactGroup, color: string | null) => {
    if (busy()) return;
    if ((group.color ?? null) === color) return closePopovers();
    setBusy(true);
    const ok = await setContactGroupColor(group.id, color);
    setBusy(false);
    if (ok) closePopovers();
  };

  const rowStateClass = (selected: boolean) =>
    selected
      ? 'bg-surface-hover text-text-main font-semibold'
      : 'text-text-secondary hover:bg-surface font-normal';

  return (
    <div class="flex flex-col min-h-0">
      <div class="flex items-center justify-between px-2 pb-2">
        <span id="group-tree-label" class="text-xs font-semibold text-text-main">
          Groups
        </span>
        <div class="flex items-center gap-0.5">
          <Show when={props.manageable}>
            <button
              type="button"
              class={ICON_BTN_CLASS}
              aria-label="New group"
              title="New group"
              onClick={() => {
                setCreating(true);
                setOpenPersisted(true);
              }}
            >
              <Plus size={14} />
            </button>
          </Show>
          <Show when={props.onCollapse}>
            {(collapse) => (
              <button
                type="button"
                class={ICON_BTN_CLASS}
                data-panel-collapse
                aria-label="Collapse groups panel"
                title="Collapse groups panel"
                onClick={() => collapse()()}
              >
                <PanelLeftClose size={14} />
              </button>
            )}
          </Show>
        </div>
      </div>

      <ul
        ref={treeRef}
        role="tree"
        aria-labelledby="group-tree-label"
        class="min-h-0 overflow-y-auto space-y-0.5"
      >
        <li role="none">
          <div
            data-key={ROOT_KEY}
            role="treeitem"
            aria-level={1}
            aria-expanded={open() ? 'true' : 'false'}
            aria-selected={props.selectedId === null ? 'true' : 'false'}
            tabindex={tabStop() === ROOT_KEY ? 0 : -1}
            class={['tree-row h-10 sm:h-8 px-2 text-xs', rowStateClass(props.selectedId === null)]}
            onClick={() => {
              setFocusKey(ROOT_KEY);
              props.onSelect(null);
            }}
            onKeyDown={(e) => handleKeyDown(e, ROOT_KEY)}
          >
            <button
              type="button"
              tabindex={-1}
              aria-hidden="true"
              class="w-4 h-4 shrink-0   justify-center    border-none bg-transparent p-0"
              onClick={(e) => {
                e.stopPropagation();
                setOpenPersisted(!open());
              }}
            >
              <ChevronDown
                size={13}
                class={['transition-transform duration-150', { '-rotate-90': !open() }]}
              />
            </button>
            <Users size={13} class="shrink-0 text-text-muted" />
            <span class="flex-1 min-w-0 truncate">All contacts</span>
            <span class="tabular-nums text-[11px] text-text-muted">{props.totalCount}</span>
          </div>

          <Show when={open()}>
            <ul role="group" class="mt-0.5 ml-[15px] pl-2 border-l border-border-light space-y-0.5">
              <Show when={creating()}>
                <li role="none" class="flex items-center gap-1 h-8 px-1">
                  <input
                    class="input-field flex-1 min-w-0 w-auto h-7 bg-bg border-accent rounded-md px-2"
                    placeholder="Group name"
                    aria-label="New group name"
                    value={newName()}
                    disabled={busy()}
                    ref={focusOnSettle(false)}
                    onInput={(e) => setNewName(e.currentTarget.value)}
                    onKeyDown={(e) => {
                      if (e.key === 'Enter') submitCreate();
                      if (e.key === 'Escape') {
                        e.stopPropagation();
                        setCreating(false);
                        setNewName('');
                      }
                    }}
                  />
                  <button
                    type="button"
                    class={ICON_BTN_CLASS}
                    aria-label="Create group"
                    disabled={busy() || newName().trim() === ''}
                    onClick={submitCreate}
                  >
                    <Check size={13} />
                  </button>
                  <button
                    type="button"
                    class={ICON_BTN_CLASS}
                    aria-label="Cancel new group"
                    onClick={() => {
                      setCreating(false);
                      setNewName('');
                    }}
                  >
                    <X size={13} />
                  </button>
                </li>
              </Show>

              {/* Keyed by id: a refetch brings new objects for the same groups, and the rows
                  (focus, an open popover, a rename) must survive it. */}
              <For each={props.groups} keyed={(g) => g.id}>
                {(g) => {
                  const key = () => groupKey(g().id);
                  const selected = () => props.selectedId === g().id;
                  const popoverOpen = () =>
                    confirmDeleteId() === g().id || colorPickId() === g().id;
                  let rowEl: HTMLDivElement | undefined;
                  return (
                    <li role="none">
                      <Show
                        when={renamingId() === g().id}
                        fallback={
                          <>
                            <div
                              ref={rowEl}
                              data-key={key()}
                              role="treeitem"
                              aria-level={2}
                              aria-selected={selected() ? 'true' : 'false'}
                              tabindex={tabStop() === key() ? 0 : -1}
                              class={[
                                'group/row',
                                'tree-row h-10 sm:h-8 px-2 text-xs',
                                rowStateClass(selected()),
                                { 'bg-surface': popoverOpen() && !selected() }
                              ]}
                              title={g().description || undefined}
                              onClick={() => {
                                setFocusKey(key());
                                props.onSelect(g().id);
                              }}
                              onKeyDown={(e) => handleKeyDown(e, key())}
                            >
                              <span
                                class="w-2 h-2 rounded-[3px] shrink-0 ring-1 ring-inset ring-white/15"
                                style={{ background: groupColor(g()) }}
                              />
                              <span class="flex-1 min-w-0 truncate">{g().name}</span>
                              <Show when={props.manageable}>
                                <span class="hidden items-center gap-0.5 group-hover/row:flex group-focus-within/row:flex">
                                  <button
                                    type="button"
                                    tabindex={-1}
                                    class={ICON_BTN_CLASS}
                                    aria-label={`Change color of ${g().name}`}
                                    aria-haspopup="dialog"
                                    title="Color (C)"
                                    onClick={(e) => {
                                      e.stopPropagation();
                                      openColorPicker(g().id);
                                    }}
                                  >
                                    <Palette size={12} />
                                  </button>
                                  <button
                                    type="button"
                                    tabindex={-1}
                                    class={ICON_BTN_CLASS}
                                    aria-label={`Rename ${g().name}`}
                                    title="Rename (F2)"
                                    onClick={(e) => {
                                      e.stopPropagation();
                                      startRename(g());
                                    }}
                                  >
                                    <Pencil size={12} />
                                  </button>
                                  <button
                                    type="button"
                                    tabindex={-1}
                                    class={[ICON_BTN_CLASS, 'hover:text-danger']}
                                    aria-label={`Delete ${g().name}`}
                                    aria-haspopup="dialog"
                                    title="Delete (Del)"
                                    onClick={(e) => {
                                      e.stopPropagation();
                                      openDeleteConfirm(g().id);
                                    }}
                                  >
                                    <Trash2 size={12} />
                                  </button>
                                </span>
                              </Show>
                              <span
                                class={[
                                  'tabular-nums text-[11px] text-text-muted min-w-4 text-right',
                                  {
                                    'group-hover/row:hidden group-focus-within/row:hidden':
                                      props.manageable
                                  }
                                ]}
                              >
                                {g().member_count}
                              </span>
                            </div>

                            {/* Delete confirmation and color picker, anchored to the row. */}
                            <Show when={props.manageable}>
                              <Popover
                                open={popoverOpen()}
                                onOpenChange={(open) => {
                                  if (!open) closePopovers();
                                }}
                                anchorRef={() => rowEl}
                                // Beside the panel when it sits next to the table (lg), below
                                // the row when the panel spans the screen.
                                placement={
                                  matchMedia('(min-width: 64rem)').matches
                                    ? 'right-start'
                                    : 'bottom-end'
                                }
                                gutter={8}
                              >
                                <Popover.Portal>
                                  <Popover.Content
                                    role={confirmDeleteId() === g().id ? 'alertdialog' : 'dialog'}
                                    aria-label={
                                      confirmDeleteId() === g().id
                                        ? `Delete group ${g().name}`
                                        : `Color for ${g().name}`
                                    }
                                    class="z-50 w-56 rounded-xl border border-border-light bg-card shadow-dropdown p-3 space-y-3 outline-none animate-popover"
                                    data-group-popover=""
                                    // Focus is placed by focusPopover() once the content renders.
                                    onOpenAutoFocus={(e) => e.preventDefault()}
                                    // Focus goes back to the row through closePopovers().
                                    onCloseAutoFocus={(e) => e.preventDefault()}
                                    onKeyDown={keepTabInside}
                                  >
                                    <Show
                                      when={confirmDeleteId() === g().id}
                                      fallback={
                                        <>
                                          <div class="flex items-center gap-2 min-w-0">
                                            <span
                                              aria-hidden="true"
                                              class="w-2.5 h-2.5 rounded-[3px] shrink-0 ring-1 ring-inset ring-white/15"
                                              style={{ background: groupColor(g()) }}
                                            />
                                            <p class="text-xs text-text-muted leading-snug m-0 truncate">
                                              Color for{' '}
                                              <strong class="font-semibold text-text-main">
                                                {g().name}
                                              </strong>
                                            </p>
                                          </div>
                                          <div
                                            role="group"
                                            aria-label="Preset colors"
                                            class="grid grid-cols-5 gap-2.5 justify-items-center px-0.5"
                                          >
                                            <For each={GROUP_PALETTE}>
                                              {(swatch) => {
                                                const chosen = () => g().color === swatch.value;
                                                return (
                                                  <button
                                                    type="button"
                                                    aria-pressed={chosen() ? 'true' : 'false'}
                                                    aria-label={swatch.name}
                                                    title={swatch.name}
                                                    data-autofocus={chosen() ? '' : undefined}
                                                    disabled={busy()}
                                                    class={[
                                                      SWATCH_CLASS,
                                                      chosen() ? SWATCH_CHOSEN_CLASS : ''
                                                    ]}
                                                    style={{ background: swatch.value }}
                                                    onClick={() => submitColor(g(), swatch.value)}
                                                  >
                                                    <Show when={chosen()}>
                                                      <Check size={13} strokeWidth={3} />
                                                    </Show>
                                                  </button>
                                                );
                                              }}
                                            </For>
                                          </div>
                                          <div class="border-t border-border-light pt-2 -mx-1 space-y-0.5">
                                            <button
                                              type="button"
                                              aria-pressed={g().color ? 'false' : 'true'}
                                              data-autofocus={g().color ? undefined : ''}
                                              disabled={busy()}
                                              class={OPTION_ROW_CLASS}
                                              onClick={() => submitColor(g(), null)}
                                            >
                                              <span
                                                aria-hidden="true"
                                                class="w-4 h-4 rounded-full shrink-0 border-2 border-dashed"
                                                style={{ 'border-color': autoGroupColor(g().id) }}
                                              />
                                              <span class="flex-1 text-left">Automatic</span>
                                              <Show when={!g().color}>
                                                <Check size={13} class="text-accent" />
                                              </Show>
                                            </button>
                                            {(() => {
                                              const custom = () =>
                                                !!g().color &&
                                                !GROUP_PALETTE.some((s) => s.value === g().color);
                                              return (
                                                <>
                                                  <button
                                                    type="button"
                                                    aria-expanded={customOpen() ? 'true' : 'false'}
                                                    data-autofocus={custom() ? '' : undefined}
                                                    disabled={busy()}
                                                    class={OPTION_ROW_CLASS}
                                                    onClick={() => setCustomOpen(!customOpen())}
                                                  >
                                                    <span
                                                      aria-hidden="true"
                                                      class={[
                                                        'w-4 h-4 rounded-full shrink-0',
                                                        {
                                                          'ring-2 ring-white/90 ring-offset-1 ring-offset-card':
                                                            custom()
                                                        }
                                                      ]}
                                                      style={{
                                                        background: custom() ? g().color! : RAINBOW
                                                      }}
                                                    />
                                                    <span class="flex-1 text-left">
                                                      Custom color
                                                    </span>
                                                    <Show when={custom()}>
                                                      <span class="font-mono text-[11px] text-text-muted">
                                                        {g().color}
                                                      </span>
                                                    </Show>
                                                  </button>
                                                  <Show when={customOpen()}>
                                                    <div class="px-1">
                                                      <ColorPicker
                                                        value={groupColor(g())}
                                                        disabled={busy()}
                                                        onApply={(hex) => submitColor(g(), hex)}
                                                        onCancel={() => setCustomOpen(false)}
                                                      />
                                                    </div>
                                                  </Show>
                                                </>
                                              );
                                            })()}
                                          </div>
                                        </>
                                      }
                                    >
                                      <div class="flex gap-2.5">
                                        <span
                                          aria-hidden="true"
                                          class="w-8 h-8 rounded-lg bg-danger/12 border border-danger/30 text-danger flex items-center justify-center shrink-0"
                                        >
                                          <Trash2 size={14} />
                                        </span>
                                        <div class="min-w-0 space-y-1">
                                          {/* Wraps rather than truncates: the full name confirms what is deleted. */}
                                          <p class="text-xs font-semibold text-text-main m-0 leading-snug break-words">
                                            Delete{' '}
                                            <span
                                              aria-hidden="true"
                                              class="inline-block w-2 h-2 mx-0.5 rounded-[3px] align-middle ring-1 ring-inset ring-white/15"
                                              style={{ background: groupColor(g()) }}
                                            />{' '}
                                            {g().name}?
                                          </p>
                                          <p class="text-[11px] text-text-muted leading-snug m-0">
                                            {g().member_count === 0
                                              ? 'The group is empty.'
                                              : `${g().member_count} contact${g().member_count === 1 ? ' leaves' : 's leave'} the group but stay${g().member_count === 1 ? 's' : ''} in the archive.`}
                                          </p>
                                        </div>
                                      </div>
                                      <div class="flex justify-end gap-1.5 pt-2.5 -mx-3 px-3 border-t border-border-light">
                                        <button
                                          type="button"
                                          data-autofocus=""
                                          class="h-7 px-2.5 rounded-md text-xs font-medium border border-border-light bg-surface text-text-secondary hover:text-text-main hover:bg-surface-hover  outline-none focus-visible:ring-2 focus-visible:ring-accent/70"
                                          onClick={() => closePopovers()}
                                        >
                                          Keep
                                        </button>
                                        <button
                                          type="button"
                                          class="h-7 px-2.5 rounded-md text-xs font-semibold    border border-danger bg-danger text-bg hover:bg-danger-dark  disabled:opacity-50  outline-none focus-visible:ring-2 focus-visible:ring-white/70"
                                          disabled={busy()}
                                          onClick={() => submitDelete(g())}
                                        >
                                          <Trash2 size={12} />
                                          {busy() ? 'Deleting…' : 'Delete group'}
                                        </button>
                                      </div>
                                    </Show>
                                  </Popover.Content>
                                </Popover.Portal>
                              </Popover>
                            </Show>
                          </>
                        }
                      >
                        <div class="flex items-center gap-1 h-8 px-1">
                          <input
                            class="input-field flex-1 min-w-0 w-auto h-7 bg-bg border-accent rounded-md px-2"
                            aria-label={`New name for ${g().name}`}
                            value={renameValue()}
                            disabled={busy()}
                            ref={focusOnSettle(true)}
                            onInput={(e) => setRenameValue(e.currentTarget.value)}
                            onKeyDown={(e) => {
                              if (e.key === 'Enter') submitRename(g());
                              if (e.key === 'Escape') {
                                e.stopPropagation();
                                setRenamingId(null);
                                focusItem(key());
                              }
                            }}
                          />
                          <button
                            type="button"
                            class={ICON_BTN_CLASS}
                            aria-label="Save name"
                            disabled={busy()}
                            onClick={() => submitRename(g())}
                          >
                            <Check size={13} />
                          </button>
                          <button
                            type="button"
                            class={ICON_BTN_CLASS}
                            aria-label="Cancel rename"
                            onClick={() => setRenamingId(null)}
                          >
                            <X size={13} />
                          </button>
                        </div>
                      </Show>
                    </li>
                  );
                }}
              </For>

              <Show when={props.groups.length === 0 && !creating()}>
                <li role="none" class="px-2 py-2 text-[11px] leading-relaxed text-text-muted">
                  <Show when={props.manageable} fallback={props.emptyHint ?? 'No groups yet.'}>
                    <span>No groups yet. </span>
                    <button
                      type="button"
                      class="text-accent hover:underline  border-none bg-transparent p-0 text-[11px] font-normal"
                      onClick={() => setCreating(true)}
                    >
                      Create the first group
                    </button>
                  </Show>
                </li>
              </Show>
            </ul>
          </Show>
        </li>
      </ul>
    </div>
  );
}
