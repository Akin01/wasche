import { createSignal, createUniqueId, Show } from 'solid-js';
import { DropdownMenu } from '@kobalte/core/dropdown-menu';
import { Popover } from '@kobalte/core/popover';
import { ChevronDown, Copy, Pencil, Trash2 } from '../../icons';
import {
  DELETE_FOR_EVERYONE_MS,
  EDIT_WINDOW_MS,
  showToast,
  type MessageDeleteScope
} from '../store';
import type { ChatMessage, ChatSendBlockReason } from '../types';
import { formatTime } from './format';

/** What a message's menu needs from its chat pane. */
export interface MessageActions {
  readonly group: boolean;
  readonly accountId: string;
  readonly connected: boolean;
  /** This number is an admin of the group: it can delete other members' messages. */
  readonly admin: boolean;
  /** Why the composer is locked, if it is. */
  readonly blocked: ChatSendBlockReason | null;
  startEdit(m: ChatMessage): void;
  deleteMessage(m: ChatMessage, scope: MessageDeleteScope): void;
  /** Focuses the message's menu button, or the chat when its row is gone. */
  refocus(m: ChatMessage): void;
}

/** Kinds whose text WhatsApp lets the sender edit: texts, and captions of photos, videos, documents. */
const EDITABLE: Partial<Record<ChatMessage['kind'], true>> = {
  text: true,
  image: true,
  video: true,
  document: true
};

/** WhatsApp's own wording for a message deleted for everyone. */
export function deletedText(m: ChatMessage): string {
  if (m.deleted === 'admin') return 'This message was deleted by admin';
  return m.from_me ? 'You deleted this message' : 'This message was deleted';
}

const MENU_ITEM =
  'flex items-center gap-2.5 min-h-8 px-2.5 py-1.5 rounded-md text-xs text-text-main cursor-pointer outline-none data-highlighted:bg-[#2a3942] data-disabled:cursor-not-allowed';

/**
 * Beside the bubble, toward the middle of the pane, so it never covers text. It shows on hover
 * and focus, and always where there is no hover (touch screens, phone widths).
 */
const MENU_BTN =
  'w-7 h-7 pointer-coarse:w-8 pointer-coarse:h-8 mt-0.5 p-0! shrink-0 rounded-full! flex items-center justify-center border-none! bg-transparent! text-text-muted! hover:text-text-main! hover:bg-[#202c33]! aria-expanded:text-text-main! aria-expanded:bg-[#202c33]! opacity-0 group-hover/msg:opacity-100 focus-visible:opacity-100 aria-expanded:opacity-100 pointer-coarse:opacity-100 max-sm:opacity-100 transition-opacity duration-100 cursor-pointer outline-none focus-visible:ring-2 focus-visible:ring-accent/70';

/**
 * Items, worked out as the menu opens. Items that can never apply to the message (Edit on
 * someone else's message, past the edit window or on a sticker) are left out, as on WhatsApp;
 * items that only wait for the account to connect show disabled with the reason under them.
 */
function MenuItems(props: {
  m: ChatMessage;
  actions: MessageActions;
  /** Runs `action` once the menu has closed; `toTrigger` false keeps focus off the chevron. */
  afterClose: (action: () => void, toTrigger: boolean) => void;
  /** Opens "Delete message?" at the chevron. */
  askDelete: () => void;
}) {
  const m = props.m;
  const a = props.actions;
  const age = Date.now() - m.timestamp_ms;
  const offline = `${a.accountId} is offline`;
  const text = !m.deleted && m.body ? m.body : null;
  const editable =
    m.from_me &&
    !m.deleted &&
    !!EDITABLE[m.kind] &&
    age < EDIT_WINDOW_MS &&
    (a.blocked === null || a.blocked === 'offline');

  const copy = () => {
    navigator.clipboard.writeText(text ?? '').then(
      () => showToast('Message text copied', 'success'),
      () => showToast('Could not copy the message text', 'error')
    );
  };

  return (
    <>
      <Show when={text}>
        <DropdownMenu.Item class={MENU_ITEM} onSelect={copy}>
          <Copy size={14} class="shrink-0" />
          Copy text
        </DropdownMenu.Item>
      </Show>
      <Show when={editable}>
        <DropdownMenu.Item
          class={MENU_ITEM}
          disabled={!a.connected}
          onSelect={() => props.afterClose(() => a.startEdit(m), false)}
        >
          <Pencil size={14} class={`shrink-0 ${a.connected ? '' : 'opacity-40'}`} />
          <span class="flex flex-col">
            <DropdownMenu.ItemLabel class={a.connected ? '' : 'opacity-40'}>
              Edit
            </DropdownMenu.ItemLabel>
            <Show when={!a.connected}>
              <DropdownMenu.ItemDescription class="text-[11px] text-text-muted">
                {offline}
              </DropdownMenu.ItemDescription>
            </Show>
          </span>
        </DropdownMenu.Item>
      </Show>
      <DropdownMenu.Item
        class={MENU_ITEM}
        disabled={!a.connected}
        // The popover takes focus as it opens, so the menu does not hand it to the chevron.
        onSelect={() => props.afterClose(props.askDelete, false)}
      >
        <Trash2 size={14} class={`shrink-0 text-danger ${a.connected ? '' : 'opacity-40'}`} />
        <span class="flex flex-col">
          <DropdownMenu.ItemLabel class={a.connected ? '' : 'opacity-40'}>
            Delete
          </DropdownMenu.ItemLabel>
          <Show when={!a.connected}>
            <DropdownMenu.ItemDescription class="text-[11px] text-text-muted">
              {offline}
            </DropdownMenu.ItemDescription>
          </Show>
        </span>
      </DropdownMenu.Item>
    </>
  );
}

const CHOICE_BTN = 'w-full h-8 px-3.5 text-xs font-medium rounded-lg cursor-pointer';

/**
 * "Delete message?" as on WhatsApp: Delete for everyone when it applies (or why it does not,
 * for an own message), Delete for me, and Cancel, which takes focus first. Worked out as it
 * opens; the chat shows the choice before WhatsApp answers.
 */
function DeleteChoices(props: {
  m: ChatMessage;
  actions: MessageActions;
  choose: (scope: MessageDeleteScope) => void;
  cancelRef: (el: HTMLButtonElement) => void;
}) {
  const m = props.m;
  const a = props.actions;
  const own = m.from_me && !m.deleted;
  // WhatsApp gives admins the same window as senders.
  const recent = Date.now() - m.timestamp_ms < DELETE_FOR_EVERYONE_MS;
  const canEveryone = own || (a.group && a.admin && !m.from_me);
  const everyone = !m.deleted && canEveryone && recent;
  return (
    <>
      <Popover.Title class="text-[13px] font-semibold text-text-main">
        Delete message?
      </Popover.Title>
      <Popover.Description as="div" class="space-y-1 text-xs leading-relaxed text-text-muted">
        <Show when={everyone}>
          <p>
            {m.from_me
              ? 'Delete for everyone replaces it with "This message was deleted" on every phone in the chat.'
              : 'Delete for everyone removes it for all members and shows that an admin deleted it.'}
          </p>
        </Show>
        <Show when={!m.deleted && canEveryone && !recent}>
          <p>It was sent more than 60 hours ago, so it can only be deleted for you.</p>
        </Show>
        <p>Delete for me removes it from your devices only.</p>
      </Popover.Description>
      <div class="flex flex-col gap-1.5 pt-1">
        <Show when={everyone}>
          <button
            type="button"
            class={`btn-danger ${CHOICE_BTN}`}
            onClick={() => props.choose('everyone')}
          >
            Delete for everyone
          </button>
        </Show>
        <button
          type="button"
          class={`${everyone ? 'btn-cancel text-danger!' : 'btn-danger'} ${CHOICE_BTN}`}
          onClick={() => props.choose('me')}
        >
          Delete for me
        </button>
        {/* Kobalte names its close button "Dismiss"; this one reads as its text. */}
        <Popover.CloseButton
          ref={props.cancelRef}
          aria-label="Cancel"
          class={`btn-cancel ${CHOICE_BTN}`}
        >
          Cancel
        </Popover.CloseButton>
      </div>
    </>
  );
}

/**
 * The chevron beside a message, the menu it opens (Copy text, Edit, Delete), and the "Delete
 * message?" popover that Delete opens at the chevron. The bubble's right-click and Shift+F10
 * open the same menu through `open`, at `point` for a right-click. Until first opened the
 * chevron is a plain button, so a long chat does not set up a menu per row.
 */
export default function MessageMenu(props: {
  m: ChatMessage;
  actions: MessageActions;
  open: boolean;
  /** Where a right-click opened the menu; null opens it at the chevron. */
  point: { x: number; y: number } | null;
  onOpenChange: (open: boolean) => void;
}) {
  let used = false;
  const mounted = () => (used ||= props.open);
  /**
   * Edit and Delete wait for the menu to close: its focus return would otherwise take focus
   * from the composer, or from the delete popover as it opens.
   */
  let pending: { action: () => void; toTrigger: boolean } | null = null;
  const chevronId = createUniqueId();
  let cancel: HTMLButtonElement | undefined;
  const [confirming, setConfirming] = createSignal(false);
  const choose = (scope: MessageDeleteScope) => {
    setConfirming(false);
    props.actions.deleteMessage(props.m, scope);
    // Deleted for me, the row and this popover go before the popover's own focus return.
    if (scope === 'me') requestAnimationFrame(() => props.actions.refocus(props.m));
  };
  const label = () =>
    `Options for ${props.m.from_me ? 'your message' : 'the message'} at ${formatTime(props.m.timestamp_ms)}`;
  return (
    <Show
      when={mounted()}
      fallback={
        <button
          type="button"
          class={MENU_BTN}
          aria-label={label()}
          aria-haspopup="menu"
          aria-expanded="false"
          onClick={() => props.onOpenChange(true)}
        >
          <ChevronDown size={15} />
        </button>
      }
    >
      <DropdownMenu
        open={props.open}
        onOpenChange={props.onOpenChange}
        placement="bottom-start"
        gutter={4}
        getAnchorRect={(anchor) =>
          props.point
            ? { x: props.point.x, y: props.point.y, width: 0, height: 0 }
            : anchor?.getBoundingClientRect()
        }
      >
        <DropdownMenu.Trigger id={chevronId} class={MENU_BTN} aria-label={label()}>
          <ChevronDown size={15} />
        </DropdownMenu.Trigger>
        <DropdownMenu.Portal>
          <DropdownMenu.Content
            class="z-50 min-w-44 p-1 rounded-lg bg-[#182229] border border-[#2a3942] shadow-xl outline-none"
            onCloseAutoFocus={(e: Event) => {
              const next = pending;
              pending = null;
              if (!next) return;
              if (!next.toTrigger) e.preventDefault();
              next.action();
            }}
          >
            <MenuItems
              m={props.m}
              actions={props.actions}
              afterClose={(action, toTrigger) => (pending = { action, toTrigger })}
              askDelete={() => setConfirming(true)}
            />
          </DropdownMenu.Content>
        </DropdownMenu.Portal>
      </DropdownMenu>
      {/* Modal: focus starts on Cancel and stays inside; Escape, Cancel and a press outside
          close it and put focus back on the chevron. Portalled, so the pane never clips it. */}
      <Popover
        open={confirming()}
        onOpenChange={setConfirming}
        anchorRef={() => document.getElementById(chevronId) ?? undefined}
        placement="bottom-start"
        gutter={6}
        modal
      >
        <Popover.Portal>
          <Popover.Content
            class="z-50 w-72 max-w-[calc(100vw-24px)] p-3.5 space-y-2 rounded-xl border border-[#2a3942] bg-[#182229] shadow-dropdown outline-none animate-popover"
            onOpenAutoFocus={(e: Event) => {
              e.preventDefault();
              requestAnimationFrame(() => cancel?.focus());
            }}
            onCloseAutoFocus={(e: Event) => {
              e.preventDefault();
              props.actions.refocus(props.m);
            }}
          >
            <DeleteChoices
              m={props.m}
              actions={props.actions}
              choose={choose}
              cancelRef={(el) => (cancel = el)}
            />
          </Popover.Content>
        </Popover.Portal>
      </Popover>
    </Show>
  );
}
