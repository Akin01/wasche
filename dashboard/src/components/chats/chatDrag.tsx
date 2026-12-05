import { createSignal, flush, onSettled, Show } from 'solid-js';
import { Columns2, MessagesSquare } from '../../icons';
import { canSplitChats, MAX_CHAT_PANES, chatPanes, moveChatPane, type ChatRef } from '../store';

/** Drag data of a chat row (tree or pinned): `{accountId, jid}` as JSON. */
const CHAT_TYPE = 'application/x-wasche-chat';

/** Starts dragging a chat from a list row. */
export function startChatDrag(e: DragEvent, ref: ChatRef) {
  if (!e.dataTransfer) return;
  e.dataTransfer.setData(CHAT_TYPE, JSON.stringify({ accountId: ref.accountId, jid: ref.jid }));
  e.dataTransfer.effectAllowed = 'copy';
}

/** Chats and files arrive in the same pane; their drop targets tell them apart by type. */
export const carriesChat = (e: DragEvent) => !!e.dataTransfer?.types.includes(CHAT_TYPE);

/** Where a dragged chat lands in a pane: in it, or in a new pane on one side. */
export type ChatDropZone = 'replace' | 'left' | 'right';

/**
 * The highlight of the zone under a dragged chat: an outer quarter for a split, the whole target
 * for a replace. Same dashed accent frame as the file drop, so both read as "drop here".
 */
export function ChatDropOverlay(props: { zone: ChatDropZone; splittable: boolean }) {
  /** Why a pane target offers no split: the pane cap, or no room for another pane. */
  const note = () => {
    if (props.zone !== 'replace' || !props.splittable) return null;
    if (chatPanes().length >= MAX_CHAT_PANES) {
      return `${MAX_CHAT_PANES} panes are open. Close one to split instead.`;
    }
    return canSplitChats()
      ? null
      : 'No room for another pane. Collapse the chat list or widen the window to split.';
  };
  return (
    <div aria-hidden="true" class="pointer-events-none absolute inset-0 z-40">
      <div
        class={[
          'absolute inset-y-2',
          props.zone === 'left'
            ? 'left-2 w-[calc(25%-0.5rem)]'
            : props.zone === 'right'
              ? 'right-2 w-[calc(25%-0.5rem)]'
              : 'inset-x-2',
          'rounded-xl border-2 border-dashed border-accent bg-bg/85 flex flex-col items-center justify-center gap-2 text-center px-3'
        ]}
      >
        <Show when={props.zone === 'replace'} fallback={<Columns2 size={24} class="text-accent" />}>
          <MessagesSquare size={24} class="text-accent" />
        </Show>
        <p class="text-sm font-semibold text-text-main">
          {props.zone === 'left'
            ? 'Split left'
            : props.zone === 'right'
              ? 'Split right'
              : 'Open here'}
        </p>
        <Show when={note()}>
          {(text) => <p class="max-w-56 text-xs text-text-muted">{text()}</p>}
        </Show>
      </div>
    </div>
  );
}

/**
 * A drop target for chats dragged from the list. The outer quarter on each side opens a new pane
 * there while another pane fits; the rest replaces this pane's chat. At 900 px and below only one
 * pane shows, so nothing is a target.
 */
export function createChatDrop(options: {
  el: () => HTMLElement | undefined;
  /** False for targets without a pane to split (the empty state). */
  splittable: boolean;
  onDrop: (ref: ChatRef, zone: ChatDropZone) => void;
}) {
  const [zone, setZone] = createSignal<ChatDropZone | null>(null);
  // Signal reads lag writes until the flush; the drop reads the plain copy.
  let zoneNow: ChatDropZone | null = null;
  let depth = 0;
  const show = (z: ChatDropZone | null) => {
    if (z === zoneNow) return;
    zoneNow = z;
    setZone(z);
  };
  const clear = () => {
    depth = 0;
    show(null);
  };
  const accepts = (e: DragEvent) =>
    carriesChat(e) && !window.matchMedia('(max-width: 900px)').matches;

  // A drag cancelled or dropped elsewhere may not send this target a final dragleave.
  onSettled(() => {
    window.addEventListener('dragend', clear);
    window.addEventListener('drop', clear);
    return () => {
      window.removeEventListener('dragend', clear);
      window.removeEventListener('drop', clear);
    };
  });

  return {
    zone,
    handlers: {
      onDragEnter: (e: DragEvent) => {
        if (!accepts(e)) return;
        e.preventDefault();
        depth++;
      },
      onDragOver: (e: DragEvent) => {
        const el = options.el();
        if (!accepts(e) || !el) return;
        e.preventDefault();
        e.dataTransfer!.dropEffect = 'copy';
        const rect = el.getBoundingClientRect();
        const x = (e.clientX - rect.left) / rect.width;
        const split = options.splittable && canSplitChats();
        show(split && x < 0.25 ? 'left' : split && x > 0.75 ? 'right' : 'replace');
      },
      onDragLeave: (e: DragEvent) => {
        if (carriesChat(e) && --depth <= 0) clear();
      },
      onDrop: (e: DragEvent) => {
        if (!accepts(e)) return;
        e.preventDefault();
        const z = zoneNow ?? 'replace';
        clear();
        try {
          const ref = JSON.parse(e.dataTransfer!.getData(CHAT_TYPE));
          if (typeof ref?.accountId === 'string' && typeof ref?.jid === 'string') {
            options.onDrop({ accountId: ref.accountId, jid: ref.jid }, z);
          }
        } catch {}
      }
    }
  };
}

const [draggedPane, setDraggedPane] = createSignal<number | null>(null);
/** The pane being dragged by its header, lifted while it follows the pointer. */
export { draggedPane };

const reducedMotion = () => window.matchMedia('(prefers-reduced-motion: reduce)').matches;

/**
 * Runs `move` and applies the new pane order to the DOM at once. The row's list moves pane
 * nodes (not always the one that moved), and a moved node's scrollers reset to the top, so
 * their offsets are put back before anything paints or scrolls.
 */
function reorderKeepingScroll(move: () => void) {
  const offsets: [HTMLElement, number, number][] = [];
  for (const el of document.querySelectorAll<HTMLElement>('[data-pane-id] *')) {
    if (el.scrollTop || el.scrollLeft) offsets.push([el, el.scrollTop, el.scrollLeft]);
  }
  move();
  flush();
  for (const [el, top, left] of offsets) {
    el.scrollTop = top;
    el.scrollLeft = left;
  }
}

/**
 * Runs `move`, then slides every pane from its old place to its new one (FLIP), so a reorder
 * reads as panes trading places rather than jumping. Panes carry `data-pane-id`; `skip` is a
 * pane placed by hand (the one being dragged).
 */
export function animatePaneMove(move: () => void, skip?: number) {
  if (reducedMotion()) return reorderKeepingScroll(move);
  const panes = () =>
    [...document.querySelectorAll<HTMLElement>('[data-pane-id]')].filter(
      (el) => el.dataset.paneId !== String(skip)
    );
  const before = new Map<string, number>();
  for (const el of panes()) before.set(el.dataset.paneId!, el.getBoundingClientRect().left);
  reorderKeepingScroll(move);
  for (const el of panes()) {
    const was = before.get(el.dataset.paneId!);
    const dx = was === undefined ? 0 : was - el.getBoundingClientRect().left;
    if (Math.abs(dx) < 1) continue;
    el.animate([{ transform: `translateX(${dx}px)` }, { transform: 'translateX(0)' }], {
      duration: 320,
      easing: 'cubic-bezier(0.22, 1, 0.36, 1)'
    });
  }
}

/** Pointer travel before a press on a pane's header becomes a drag. */
const LIFT_AFTER_PX = 5;

/**
 * Drags a pane by its header: past a few pixels the pane lifts and follows the pointer along
 * the row (kept within it). Once its middle passes a neighbour's middle they swap, the
 * neighbour sliding over; on release the pane settles into its slot. Positions use
 * `offsetLeft`, which ignores the neighbours' running slide animations.
 */
export function beginPaneDrag(e: PointerEvent, id: number) {
  if (e.button !== 0 || window.matchMedia('(max-width: 900px)').matches) return;
  const el = document.querySelector<HTMLElement>(`[data-pane-id="${id}"]`);
  const row = el?.parentElement;
  if (!el || !row) return;
  const pane = el;
  const startX = e.clientX;
  const startY = e.clientY;
  const startLeft = pane.offsetLeft;
  let dx = 0;
  let lifted = false;
  let frame = 0;

  const paneEl = (paneId: number) => row.querySelector<HTMLElement>(`[data-pane-id="${paneId}"]`);
  /** Where the pane is drawn: its starting place plus the pointer's travel, inside the row. */
  const drawnLeft = () => {
    const all = [...row.querySelectorAll<HTMLElement>('[data-pane-id]')];
    const first = all[0];
    const last = all[all.length - 1];
    const max = last.offsetLeft + last.offsetWidth - pane.offsetWidth;
    return Math.min(max, Math.max(first.offsetLeft, startLeft + dx));
  };
  const place = () => {
    pane.style.transform = `translateX(${drawnLeft() - pane.offsetLeft}px)`;
  };
  const swapIfPassed = () => {
    const ids = chatPanes().map((p) => p.id);
    const at = ids.indexOf(id);
    const middle = drawnLeft() + pane.offsetWidth / 2;
    const next = at + 1 < ids.length ? paneEl(ids[at + 1]) : null;
    const prev = at > 0 ? paneEl(ids[at - 1]) : null;
    let to = at;
    // Reaching a neighbour's middle counts: the row clamps the end panes to exactly there.
    if (next && middle >= next.offsetLeft + next.offsetWidth / 2) to = at + 1;
    else if (prev && middle <= prev.offsetLeft + prev.offsetWidth / 2) to = at - 1;
    if (to === at) return;
    animatePaneMove(() => moveChatPane(id, to), id);
    // The pane's slot moved with the new order: draw it against that slot.
    place();
  };

  const onMove = (ev: PointerEvent) => {
    dx = ev.clientX - startX;
    if (!lifted) {
      if (Math.hypot(dx, ev.clientY - startY) < LIFT_AFTER_PX) return;
      lifted = true;
      setDraggedPane(id);
      pane.style.zIndex = '30';
      pane.style.willChange = 'transform';
      document.body.style.cursor = 'grabbing';
      document.body.style.userSelect = 'none';
    }
    cancelAnimationFrame(frame);
    frame = requestAnimationFrame(() => {
      place();
      swapIfPassed();
    });
  };
  const finish = () => {
    window.removeEventListener('pointermove', onMove);
    window.removeEventListener('pointerup', finish);
    window.removeEventListener('pointercancel', finish);
    cancelAnimationFrame(frame);
    if (!lifted) return;
    document.body.style.cursor = '';
    document.body.style.userSelect = '';
    setDraggedPane(null);
    const from = pane.style.transform;
    pane.style.transform = '';
    pane.style.willChange = '';
    const settled = () => (pane.style.zIndex = '');
    if (reducedMotion() || !from) return settled();
    const settle = pane.animate([{ transform: from }, { transform: 'translateX(0)' }], {
      duration: 220,
      easing: 'cubic-bezier(0.22, 1, 0.36, 1)'
    });
    settle.onfinish = settled;
    settle.oncancel = settled;
  };
  window.addEventListener('pointermove', onMove);
  window.addEventListener('pointerup', finish);
  window.addEventListener('pointercancel', finish);
}
