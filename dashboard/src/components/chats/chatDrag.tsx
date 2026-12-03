import { createSignal, onSettled, Show } from 'solid-js';
import { Columns2, MessagesSquare } from '../../icons';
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
