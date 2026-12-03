import { createSignal, onSettled, Show } from 'solid-js';
import { ArrowLeftRight, Columns2, MessagesSquare } from '../../icons';
import { canSplitChats, MAX_CHAT_PANES, chatPanes, type ChatRef } from '../store';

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
        class={`absolute inset-y-2 ${
          props.zone === 'left'
            ? 'left-2 w-[calc(25%-0.5rem)]'
            : props.zone === 'right'
              ? 'right-2 w-[calc(25%-0.5rem)]'
              : 'inset-x-2'
        } rounded-xl border-2 border-dashed border-accent bg-bg/85 flex flex-col items-center justify-center gap-2 text-center px-3`}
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

/** Drag data of a pane dragged by its header: the pane id. */
const PANE_TYPE = 'application/x-wasche-pane';

// Drag data is unreadable until the drop, so the dragged pane is kept here for dragover.
let draggedPaneNow: number | null = null;
const [draggedPane, setDraggedPane] = createSignal<number | null>(null);
/** The pane being dragged by its header, dimmed while it moves. */
export { draggedPane };

/** Starts dragging a pane by its header; `image` (the header row) is what follows the pointer. */
export function startPaneDrag(e: DragEvent, id: number, image?: HTMLElement) {
  if (!e.dataTransfer) return;
  e.dataTransfer.setData(PANE_TYPE, String(id));
  e.dataTransfer.effectAllowed = 'move';
  if (image) {
    const rect = image.getBoundingClientRect();
    e.dataTransfer.setDragImage(image, e.clientX - rect.left, e.clientY - rect.top);
  }
  draggedPaneNow = id;
  setDraggedPane(id);
}

export function endPaneDrag() {
  draggedPaneNow = null;
  setDraggedPane(null);
}

/**
 * Runs `move`, then slides every pane from its old place to its new one (FLIP), so a reorder
 * reads as panes trading places rather than jumping. Panes carry `data-pane-id`.
 */
export function animatePaneMove(move: () => void) {
  if (window.matchMedia('(prefers-reduced-motion: reduce)').matches) return move();
  const panes = () => document.querySelectorAll<HTMLElement>('[data-pane-id]');
  const before = new Map<string, number>();
  for (const el of panes()) before.set(el.dataset.paneId!, el.getBoundingClientRect().left);
  move();
  // The DOM has the new order by the next frame, which runs before it paints.
  requestAnimationFrame(() => {
    for (const el of panes()) {
      const was = before.get(el.dataset.paneId!);
      const dx = was === undefined ? 0 : was - el.getBoundingClientRect().left;
      if (Math.abs(dx) < 1) continue;
      el.animate([{ transform: `translateX(${dx}px)` }, { transform: 'translateX(0)' }], {
        duration: 320,
        easing: 'cubic-bezier(0.22, 1, 0.36, 1)'
      });
    }
  });
}

export const carriesPane = (e: DragEvent) => !!e.dataTransfer?.types.includes(PANE_TYPE);

/** The index a pane takes in the row when it lands on a side of another pane. */
export function paneMoveIndex(id: number, targetId: number, side: 'left' | 'right') {
  const ids = chatPanes().map((p) => p.id);
  const from = ids.indexOf(id);
  const target = ids.indexOf(targetId);
  if (from < 0 || target < 0 || from === target) return null;
  let at = target + (side === 'right' ? 1 : 0);
  if (from < at) at--;
  return at === from ? null : at;
}

/** Where a dragged pane lands: the half of the target pane it is over. */
export function PaneMoveOverlay(props: { side: 'left' | 'right' }) {
  return (
    <div aria-hidden="true" class="pointer-events-none absolute inset-0 z-40">
      <div
        class={`absolute inset-y-2 ${
          props.side === 'left' ? 'left-2' : 'right-2'
        } w-[calc(50%-0.75rem)] rounded-xl border-2 border-dashed border-accent bg-bg/85 flex flex-col items-center justify-center gap-2 text-center px-3`}
      >
        <ArrowLeftRight size={24} class="text-accent" />
        <p class="text-sm font-semibold text-text-main">Move here</p>
      </div>
    </div>
  );
}

/**
 * A drop target for panes dragged by their header: the left or right half of this pane puts the
 * dragged pane on that side of it. Drops that would not change the order are not offered.
 */
export function createPaneMove(options: {
  el: () => HTMLElement | undefined;
  paneId: () => number;
  onMove: (id: number, to: number) => void;
}) {
  const [side, setSide] = createSignal<'left' | 'right' | null>(null);
  let sideNow: 'left' | 'right' | null = null;
  let depth = 0;
  const show = (s: 'left' | 'right' | null) => {
    if (s === sideNow) return;
    sideNow = s;
    setSide(s);
  };
  const clear = () => {
    depth = 0;
    show(null);
  };
  const accepts = (e: DragEvent) =>
    carriesPane(e) && draggedPaneNow !== null && draggedPaneNow !== options.paneId();
  const target = (e: DragEvent) => {
    const el = options.el();
    if (!el || draggedPaneNow === null) return null;
    const rect = el.getBoundingClientRect();
    const s: 'left' | 'right' = e.clientX - rect.left < rect.width / 2 ? 'left' : 'right';
    const to = paneMoveIndex(draggedPaneNow, options.paneId(), s);
    return to === null ? null : { side: s, to };
  };

  onSettled(() => {
    window.addEventListener('dragend', clear);
    window.addEventListener('drop', clear);
    return () => {
      window.removeEventListener('dragend', clear);
      window.removeEventListener('drop', clear);
    };
  });

  return {
    side,
    handlers: {
      onDragEnter: (e: DragEvent) => {
        if (!accepts(e)) return;
        e.preventDefault();
        depth++;
      },
      onDragOver: (e: DragEvent) => {
        if (!accepts(e)) return;
        const t = target(e);
        show(t?.side ?? null);
        if (!t) return;
        e.preventDefault();
        e.dataTransfer!.dropEffect = 'move';
      },
      onDragLeave: (e: DragEvent) => {
        if (carriesPane(e) && --depth <= 0) clear();
      },
      onDrop: (e: DragEvent) => {
        if (!accepts(e)) return;
        e.preventDefault();
        const t = target(e);
        const id = draggedPaneNow;
        clear();
        if (t && id !== null) options.onMove(id, t.to);
      }
    }
  };
}
