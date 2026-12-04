import { createEffect, createMemo, createSignal, createUniqueId, Show } from 'solid-js';
import {
  AlertTriangle,
  ArrowLeft,
  GripHorizontal,
  FileUp,
  Info,
  Pin,
  RefreshCw,
  Search,
  User,
  X,
  MoreVertical,
  CheckCheck,
  MessageSquareDot
} from '../../icons';
import { DropdownMenu } from '@kobalte/core/dropdown-menu';
import {
  chatKindOf,
  chatPanes,
  closeChatPane,
  focusChatPane,
  moveChatPane,
  groupChats,
  isChatPinned,
  openChat,
  personalChats,
  showChatList,
  toggleChatPin,
  chatListEntry,
  chatReadBusy,
  markChatRead,
  markChatUnread,
  type ChatPane
} from '../store';
import type { GroupChatDetail, PersonalChatDetail } from '../types';
import { MaskedPhone } from '../MaskedPhone';
import Segmented from '../Segmented';
import { groupTitle, initials, personalTitle, ROLE_BADGE, ROLE_LABEL } from './format';
import ChatMessages from './ChatMessages';
import ChatComposer from './ChatComposer';
import GroupChatMembers from './GroupChatMembers';
import GroupChatInfo from './GroupChatInfo';
import PersonalChatInfo from './PersonalChatInfo';
import ChatAvatar from './ChatAvatar';
import ChatFindBar from './ChatFindBar';
import TipButton from '../TipButton';
import {
  animatePaneMove,
  beginPaneDrag,
  carriesChat,
  ChatDropOverlay,
  createChatDrop,
  draggedPane
} from './chatDrag';
/** Rows of the header's More menu. */
const MENU_ITEM =
  'flex items-center gap-2.5 h-8 px-2.5 rounded-md text-xs text-text-main cursor-pointer outline-none data-highlighted:bg-[#2a3942] data-disabled:opacity-40 data-disabled:cursor-not-allowed';

/** Icon buttons of the pane header: 32 px beside the title, 40 px touch targets on phones. */
const PANE_BTN =
  'w-8 h-8 max-[900px]:w-10 max-[900px]:h-10 p-0! shrink-0 rounded-lg! flex items-center justify-center border-none! bg-transparent! text-text-muted! hover:text-text-main! hover:bg-[#2a3942]! aria-pressed:text-accent! aria-pressed:bg-[#202c33]! aria-expanded:text-accent! aria-expanded:bg-[#202c33]! disabled:opacity-40 disabled:cursor-not-allowed disabled:hover:bg-transparent! aria-disabled:opacity-40 aria-disabled:cursor-not-allowed aria-disabled:hover:bg-transparent! aria-disabled:hover:text-text-muted! cursor-pointer outline-none focus-visible:ring-2 focus-visible:ring-accent/70';

/**
 * One chat pane: a one-row header (Pin, Refresh, Search, Info, Close pane), the messages and the
 * composer. Search (or Ctrl/Cmd+F inside the pane) opens a bar under the header that steps
 * through this chat's matches. Info opens a drawer over this pane only: members and group info,
 * or the person's contact info; it and the search bar close each other. Chats dragged from the
 * list drop here to replace this chat or to split beside it, and with several panes open the
 * header drags the pane to another place in the row.
 */
export default function ChatDetail(props: {
  pane: ChatPane;
  focused: boolean;
  /** More than one pane is open: the focused one gets a ring, and each a Close pane button. */
  multiple: boolean;
  class?: string;
}) {
  const session = () => props.pane.session;
  const chat = () => props.pane.session.ref;
  const drawerId = createUniqueId();
  const [infoOpen, setInfoOpen] = createSignal(false);
  /** The drawer's content mounts on first open and stays, so reopening is instant. */
  const [infoUsed, setInfoUsed] = createSignal(false);
  const [infoTab, setInfoTab] = createSignal<'members' | 'info'>('members');
  const [memberFilter, setMemberFilter] = createSignal('');
  let section: HTMLElement | undefined;
  let infoBtn: HTMLButtonElement | undefined;
  let drawer: HTMLElement | undefined;

  const openInfo = () => {
    setFindOpen(false);
    setInfoUsed(true);
    setInfoOpen(true);
    requestAnimationFrame(() => drawer?.focus({ preventScroll: true }));
  };
  const closeInfo = () => {
    setInfoOpen(false);
    infoBtn?.focus();
  };
  // A press in this pane outside the drawer closes it; the Info button toggles it itself. Other
  // panes keep their own drawers. Focus stays with what was pressed, unlike Escape and Close.
  const closeInfoOnOutsidePress = (e: PointerEvent) => {
    if (!infoOpen() || e.button !== 0) return;
    const t = e.target;
    if (t instanceof Node && !drawer?.contains(t) && !infoBtn?.contains(t)) setInfoOpen(false);
  };

  // Search in this chat. The bar mounts while open and starts empty each time; the drawer and
  // the bar both cover the top of the messages, so opening one closes the other.
  const findId = createUniqueId();
  const [findOpen, setFindOpen] = createSignal(false);
  let findBtn: HTMLButtonElement | undefined;
  let findInput: HTMLInputElement | undefined;
  const openFind = () => {
    setInfoOpen(false);
    setFindOpen(true);
    // Already open: back to its field. A new bar focuses its field itself once it renders.
    findInput?.focus({ preventScroll: true });
    findInput?.select();
  };
  const closeFind = () => {
    setFindOpen(false);
    findInput = undefined;
    findBtn?.focus();
  };
  // Another chat in this pane: its matches are not this one's.
  createEffect(session, () => {
    setFindOpen(false);
    findInput = undefined;
  });

  // Files dragged over the chat: the composer stages them on drop. The depth counter keeps the
  // overlay up while the pointer crosses child elements, which each fire enter/leave.
  let stageDrop: ((files: File[]) => void) | undefined;
  let dragDepth = 0;
  const [dragging, setDragging] = createSignal(false);
  const carriesFiles = (e: DragEvent) => !!e.dataTransfer?.types.includes('Files');
  const canDrop = () =>
    !!stageDrop && !detail()?.send_block_reason && !infoOpen() && !session().editing();
  const endDrag = () => {
    dragDepth = 0;
    setDragging(false);
  };

  const chatDrop = createChatDrop({
    el: () => section,
    splittable: true,
    onDrop: (ref, zone) => openChat(ref, { paneId: props.pane.id, side: zone })
  });
  /** Alt+Shift+Left or Right moves the pane one place, outside text fields. */
  const movePaneByKey = (e: KeyboardEvent) => {
    if (!e.altKey || !e.shiftKey || e.ctrlKey || e.metaKey || !props.multiple) return false;
    if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return false;
    const t = e.target;
    if (
      t instanceof HTMLInputElement ||
      t instanceof HTMLTextAreaElement ||
      (t instanceof HTMLElement && t.isContentEditable)
    ) {
      return false;
    }
    e.preventDefault();
    const at = chatPanes().findIndex((p) => p.id === props.pane.id);
    // Moving the pane in the DOM can drop focus; put it back where it was.
    const active = document.activeElement as HTMLElement | null;
    animatePaneMove(() => moveChatPane(props.pane.id, at + (e.key === 'ArrowLeft' ? -1 : 1)));
    requestAnimationFrame(() => {
      if (active && document.activeElement !== active) active.focus({ preventScroll: true });
    });
    return true;
  };

  /** The grip and the photo and name drag the pane along the row (several panes, wide screens). */
  const startHeaderDrag = (e: PointerEvent) => {
    if (!props.multiple) return;
    // Keeps the press from selecting header text while the pane moves.
    e.preventDefault();
    beginPaneDrag(e, props.pane.id);
  };

  const isGroup = () => chatKindOf(chat().jid) === 'group';
  const isThisChat = (c: { account_id: string; jid: string }) =>
    c.jid === chat().jid && c.account_id === chat().accountId;

  const detail = () => session().detail();
  const groupDetail = (): GroupChatDetail | null => {
    const d = detail();
    return d?.kind === 'group' ? d : null;
  };
  const personalDetail = (): PersonalChatDetail | null => {
    const d = detail();
    return d?.kind === 'personal' ? d : null;
  };
  /** Full details once loaded; until then the list entry, so the header shows at once. */
  const groupSummary = () => groupDetail() ?? groupChats().find(isThisChat);
  const personalSummary = () => personalDetail() ?? personalChats().find(isThisChat);

  /** The person's number: from the list or details, else the user part of a phone-number JID. */
  const phone = () =>
    personalSummary()?.phone_number ??
    (chat().jid.endsWith('@s.whatsapp.net') ? `+${chat().jid.split('@')[0]}` : null);
  const title = () => {
    if (isGroup()) {
      const g = groupSummary();
      return g ? groupTitle(g) : chat().jid;
    }
    return personalTitle({ name: personalSummary()?.name ?? null, phone_number: phone() });
  };
  const memberCount = () =>
    groupDetail()?.participants.length ?? groupSummary()?.participant_count ?? null;
  const connected = () => detail()?.connected ?? true;
  const role = () => groupSummary()?.self_role;
  const pinned = () => isChatPinned(chat());
  const loading = () => session().detailLoading();
  const infoLabel = () => (isGroup() ? 'Group info' : 'Contact info');

  /** The list entry carries the unread state; the details do not. */
  const listed = createMemo(() => chatListEntry(chat()));
  const needsRead = () => {
    const c = listed();
    return !!c && ((c.unread_count ?? 0) > 0 || !!c.marked_unread);
  };
  const readBlocked = () => !connected() || chatReadBusy(chat());
  const markRead = () => !readBlocked() && markChatRead(chat());

  const refresh = () => {
    session().fetchDetail(true);
    session().pollMessages();
  };

  const back = () => {
    // Opened from the list: going back keeps browser history in step.
    if (window.history.state?.fromList) window.history.back();
    else showChatList();
  };

  const parent = () => {
    const d = groupDetail();
    if (!d?.parent_jid) return null;
    const jid = d.parent_jid;
    const listed = groupChats().find((g) => g.jid === jid && g.account_id === d.account_id);
    return { jid, name: d.parent_subject || (listed ? groupTitle(listed) : jid), listed: !!listed };
  };

  const onKeyDown = (e: KeyboardEvent) => {
    if (movePaneByKey(e)) return;
    if (
      (e.ctrlKey || e.metaKey) &&
      !e.altKey &&
      !e.shiftKey &&
      e.key.toLowerCase() === 'f' &&
      !e.defaultPrevented
    ) {
      e.preventDefault();
      openFind();
      return;
    }
    if (e.key !== 'Escape' || !infoOpen() || e.defaultPrevented) return;
    // A search field's Escape clears it first.
    const t = e.target;
    if (t instanceof HTMLInputElement && t.type === 'search' && t.value) return;
    e.preventDefault();
    closeInfo();
  };

  return (
    <section
      ref={section}
      data-pane-id={props.pane.id}
      aria-label={title()}
      aria-keyshortcuts={props.multiple ? 'Alt+Shift+ArrowLeft Alt+Shift+ArrowRight' : undefined}
      class={`card relative flex flex-col min-h-0 overflow-hidden ${
        props.multiple && props.focused ? 'border-accent/60!' : ''
      } ${
        draggedPane() === props.pane.id
          ? 'border-accent/60! shadow-[0_18px_48px_-12px_rgba(0,0,0,0.75)]'
          : ''
      } ${props.class ?? ''}`}
      onPointerDown={(e) => {
        focusChatPane(props.pane.id);
        closeInfoOnOutsidePress(e);
      }}
      onFocusIn={() => focusChatPane(props.pane.id)}
      onKeyDown={onKeyDown}
      {...chatDrop.handlers}
    >
      {/* Header: one row. With several panes, its photo and name (and the grip shown on hover)
          drag the pane to another place in the row. */}
      <div class="@container/header group/header relative flex items-center gap-2.5 pl-4 pr-2.5 py-2.5 max-[900px]:px-3 border-b border-border">
        <Show when={props.multiple}>
          <div
            aria-hidden="true"
            title="Drag to move this pane"
            class="max-[900px]:hidden absolute top-0 left-1/2 -translate-x-1/2 h-3 px-2 flex items-center justify-center rounded-b-md text-text-muted hover:text-text-main hover:bg-[#2a3942] opacity-0 group-hover/header:opacity-100 transition-opacity duration-150 cursor-grab active:cursor-grabbing touch-none"
            onPointerDown={startHeaderDrag}
          >
            <GripHorizontal size={14} />
          </div>
        </Show>
        <button
          type="button"
          class={`${PANE_BTN} min-[901px]:hidden!`}
          aria-label="Back to chats"
          title="Back to chats"
          onClick={back}
        >
          <ArrowLeft size={16} />
        </button>
        <div
          class={`flex-1 min-w-0 flex items-center gap-2.5 ${
            props.multiple ? 'min-[901px]:cursor-grab min-[901px]:active:cursor-grabbing' : ''
          }`}
          title={props.multiple ? 'Drag to move this pane (or Alt+Shift+Left or Right)' : undefined}
          onPointerDown={startHeaderDrag}
        >
          <div class="max-[900px]:hidden">
            {/* Initials when the chat has no picture; a person known only by number gets an icon. */}
            <ChatAvatar
              chat={chat()}
              size={36}
              class="border border-border-light"
              fallback={
                <div
                  aria-hidden="true"
                  class="w-9 h-9 shrink-0 rounded-full bg-[#202c33] border border-border-light flex items-center justify-center text-[11px] font-bold text-accent"
                >
                  <Show when={isGroup() || personalSummary()?.name} fallback={<User size={16} />}>
                    {initials(title())}
                  </Show>
                </div>
              }
            />
          </div>
          <div class="flex-1 min-w-0">
            <div class="flex items-center gap-2 min-w-0">
              <h2 class="text-sm max-[900px]:text-[15px] font-bold text-text-main truncate leading-5">
                {title()}
              </h2>
              <Show when={role() === 'admin' || role() === 'superadmin'}>
                <span class={`${ROLE_BADGE[role()!]} shrink-0`}>{ROLE_LABEL[role()!]}</span>
              </Show>
              <Show when={groupSummary()?.left_at}>
                <span class={`${ROLE_BADGE.left} shrink-0`}>Left</span>
              </Show>
              <Show when={!connected()}>
                <span class={`${ROLE_BADGE.offline} shrink-0`}>Offline</span>
              </Show>
            </div>
            <p class="text-[11px] leading-[14px] text-text-muted truncate mt-0.5 tabular-nums">
              {chat().accountId}
              <Show
                when={isGroup()}
                fallback={
                  <Show
                    when={phone()}
                    fallback={
                      <span class="max-[900px]:hidden" title={chat().jid}>
                        {' · '}
                        <span class="font-mono">{chat().jid}</span>
                      </span>
                    }
                  >
                    {(p) => (
                      <>
                        {' · '}
                        <MaskedPhone value={p()} />
                      </>
                    )}
                  </Show>
                }
              >
                <Show when={memberCount() !== null}>
                  {' · '}
                  {memberCount()} member{memberCount() === 1 ? '' : 's'}
                </Show>
                <span class="max-[900px]:hidden" title={chat().jid}>
                  {' · '}
                  <span class="font-mono">{chat().jid}</span>
                </span>
              </Show>
            </p>
          </div>
        </div>
        <div class="flex items-center gap-0.5 shrink-0">
          {/* Narrow panes (three side by side) keep the title readable: Pin and Refresh move
              into a More menu. */}
          <TipButton
            placement="bottom"
            class={`${PANE_BTN} @max-[480px]/header:hidden!`}
            aria-label="Pin chat"
            aria-pressed={pinned() ? 'true' : 'false'}
            tip={pinned() ? 'Unpin from the chat list' : 'Pin to the top of the chat list'}
            onClick={() => toggleChatPin(chat())}
          >
            <Pin size={15} fill={pinned() ? 'currentColor' : 'none'} />
          </TipButton>
          <TipButton
            placement="bottom"
            class={`${PANE_BTN} @max-[480px]/header:hidden!`}
            aria-label={isGroup() ? 'Refresh group details' : 'Refresh chat'}
            aria-disabled={!connected() || loading() ? 'true' : undefined}
            tip={
              connected()
                ? 'Refresh details and messages'
                : `${chat().accountId} is offline. Showing cached details`
            }
            onClick={() => connected() && !loading() && refresh()}
          >
            <RefreshCw size={15} class={loading() ? 'animate-spin' : ''} />
          </TipButton>
          {/* One slot: Mark as read while the chat is unread, else Mark as unread. Neither
              happens on its own: opening or reading a chat sends no receipts. */}
          <Show
            when={needsRead()}
            fallback={
              <TipButton
                placement="bottom"
                class={`${PANE_BTN} @max-[480px]/header:hidden!`}
                aria-label="Mark as unread"
                aria-disabled={readBlocked() ? 'true' : undefined}
                tip={
                  connected()
                    ? 'Mark as unread. Only your phone and this list change'
                    : `${chat().accountId} is offline`
                }
                onClick={() => !readBlocked() && markChatUnread(chat())}
              >
                <MessageSquareDot size={15} />
              </TipButton>
            }
          >
            <TipButton
              placement="bottom"
              class={`${PANE_BTN} @max-[480px]/header:hidden!`}
              aria-label="Mark as read"
              aria-disabled={readBlocked() ? 'true' : undefined}
              tip={
                connected()
                  ? 'Mark as read. Senders see blue ticks'
                  : `${chat().accountId} is offline. Connect it to mark as read`
              }
              onClick={markRead}
            >
              <CheckCheck size={16} class="text-accent-hover" />
            </TipButton>
          </Show>
          <DropdownMenu placement="bottom-end" gutter={6}>
            <DropdownMenu.Trigger
              class={`${PANE_BTN} @min-[481px]/header:hidden!`}
              aria-label="More actions"
            >
              <MoreVertical size={16} />
            </DropdownMenu.Trigger>
            <DropdownMenu.Portal>
              <DropdownMenu.Content class="z-50 min-w-48 p-1 rounded-lg bg-[#182229] border border-[#2a3942] shadow-xl outline-none">
                <DropdownMenu.Item class={MENU_ITEM} onSelect={() => toggleChatPin(chat())}>
                  <Pin size={14} fill={pinned() ? 'currentColor' : 'none'} />
                  {pinned() ? 'Unpin chat' : 'Pin chat'}
                </DropdownMenu.Item>
                <DropdownMenu.Item
                  class={MENU_ITEM}
                  disabled={!connected() || loading()}
                  onSelect={refresh}
                >
                  <RefreshCw size={14} class={loading() ? 'animate-spin' : ''} />
                  {connected() ? 'Refresh' : 'Refresh (offline)'}
                </DropdownMenu.Item>
                <DropdownMenu.Item
                  class={MENU_ITEM}
                  disabled={readBlocked()}
                  onSelect={() => (needsRead() ? markRead() : markChatUnread(chat()))}
                >
                  <Show when={needsRead()} fallback={<MessageSquareDot size={14} />}>
                    <CheckCheck size={14} />
                  </Show>
                  {needsRead() ? 'Mark as read' : 'Mark as unread'}
                  {connected() ? '' : ' (offline)'}
                </DropdownMenu.Item>
              </DropdownMenu.Content>
            </DropdownMenu.Portal>
          </DropdownMenu>
          <TipButton
            ref={findBtn}
            placement="bottom"
            class={PANE_BTN}
            aria-label="Search in chat"
            aria-expanded={findOpen() ? 'true' : 'false'}
            aria-controls={findOpen() ? findId : undefined}
            aria-keyshortcuts="Control+F Meta+F"
            tip={findOpen() ? 'Close search' : 'Search in chat (Ctrl+F)'}
            onClick={() => (findOpen() ? closeFind() : openFind())}
          >
            <Search size={15} />
          </TipButton>
          <TipButton
            ref={infoBtn}
            placement="bottom"
            class={PANE_BTN}
            aria-label={infoLabel()}
            aria-expanded={infoOpen() ? 'true' : 'false'}
            aria-controls={drawerId}
            tip={infoOpen() ? `Close ${infoLabel().toLowerCase()}` : infoLabel()}
            onClick={() => (infoOpen() ? closeInfo() : openInfo())}
          >
            <Info size={16} />
          </TipButton>
          <Show when={props.multiple}>
            <TipButton
              placement="bottom"
              class={`${PANE_BTN} max-[900px]:hidden!`}
              aria-label="Close pane"
              tip="Close pane"
              onClick={() => closeChatPane(props.pane.id)}
            >
              <X size={16} />
            </TipButton>
          </Show>
        </div>
      </div>

      {/* Detail problems */}
      <Show when={session().detailError() || groupDetail()?.fetch_error}>
        {(err) => (
          <div
            role="alert"
            class="flex items-center gap-2.5 px-4 py-2 max-[900px]:px-3 bg-warning-dim border-b border-border text-xs text-warning"
          >
            <AlertTriangle size={14} class="shrink-0" />
            <span class="flex-1 min-w-0 truncate" title={err()}>
              {detail()
                ? 'Showing cached details. '
                : isGroup()
                  ? "Couldn't load the group details. "
                  : "Couldn't load the chat details. "}
              {err()}
            </span>
            <button
              type="button"
              class="btn-secondary h-7! px-2.5! text-xs! font-medium rounded-md shrink-0 cursor-pointer disabled:opacity-50"
              disabled={loading() || (!!detail() && !connected())}
              onClick={() => session().fetchDetail(!!detail())}
            >
              Retry
            </button>
          </div>
        )}
      </Show>

      <div class="relative flex-1 min-h-0 flex flex-col">
        <Show when={findOpen()}>
          <ChatFindBar
            id={findId}
            session={session()}
            buttonClass={PANE_BTN}
            senderFallback={isGroup() ? 'Unknown sender' : title()}
            inputRef={(el) => (findInput = el)}
            onClose={closeFind}
          />
        </Show>
        {/* Covered by the drawer while it is open, so it leaves the tab order too. */}
        <div
          inert={infoOpen()}
          class="relative flex-1 min-h-0 flex flex-col"
          onDragEnter={(e) => {
            if (!carriesFiles(e) || carriesChat(e)) return;
            e.preventDefault();
            dragDepth++;
            setDragging(true);
          }}
          onDragOver={(e) => {
            if (!carriesFiles(e) || carriesChat(e)) return;
            e.preventDefault();
            e.dataTransfer!.dropEffect = canDrop() ? 'copy' : 'none';
          }}
          onDragLeave={(e) => {
            if (carriesFiles(e) && !carriesChat(e) && --dragDepth <= 0) endDrag();
          }}
          onDrop={(e) => {
            if (!carriesFiles(e) || carriesChat(e)) return;
            e.preventDefault();
            endDrag();
            if (canDrop()) stageDrop!(Array.from(e.dataTransfer!.files));
          }}
        >
          <Show when={session()} keyed>
            {(s) => <ChatMessages session={s} />}
          </Show>
          <Show when={session()} keyed>
            {(s) => (
              <ChatComposer
                chat={s.ref}
                session={s}
                title={title()}
                detail={detail()}
                bindDrop={(stage) => {
                  stageDrop = stage;
                  return () => {
                    if (stageDrop === stage) stageDrop = undefined;
                  };
                }}
              />
            )}
          </Show>
          <Show when={dragging() && canDrop()}>
            <div
              aria-hidden="true"
              class="pointer-events-none absolute inset-2 z-30 rounded-xl border-2 border-dashed border-accent bg-bg/85 flex flex-col items-center justify-center gap-2 text-center px-6 animate-fade"
            >
              <FileUp size={28} class="text-accent" />
              <p class="text-sm font-semibold text-text-main">Drop to attach to {title()}</p>
              <p class="text-xs text-text-muted">
                Photos and videos are sent as media, other files as documents.
              </p>
            </div>
          </Show>
        </div>

        {/* Info drawer: over this pane's messages and composer, not a modal. */}
        <aside
          ref={drawer}
          id={drawerId}
          role="complementary"
          aria-label={infoLabel()}
          tabindex="-1"
          inert={!infoOpen()}
          class={`absolute inset-y-0 right-0 z-20 w-[min(380px,90%)] flex flex-col bg-sidebar border-l border-border-light shadow-[-16px_0_24px_-16px_rgba(0,0,0,0.6)] outline-none duration-180 ease-out motion-reduce:transition-none ${
            // Visible at once on open (so it takes focus); hidden only after the fade on close.
            infoOpen()
              ? 'transition-[translate,opacity] translate-x-0 opacity-100 visible'
              : 'transition-[translate,opacity,visibility] translate-x-3 opacity-0 invisible'
          }`}
        >
          <Show when={infoUsed()}>
            <div class="flex items-center gap-2 pl-4 pr-2.5 h-12 shrink-0 border-b border-border">
              <h3 class="flex-1 min-w-0 truncate text-sm font-semibold text-text-main">
                {infoLabel()}
              </h3>
              <TipButton
                placement="left"
                class={PANE_BTN}
                aria-label={`Close ${infoLabel().toLowerCase()}`}
                tip="Close (Esc)"
                onClick={closeInfo}
              >
                <X size={16} />
              </TipButton>
            </div>
            <Show
              when={isGroup()}
              fallback={
                <div class="flex-1 min-h-0 overflow-y-auto">
                  <PersonalChatInfo
                    chat={chat()}
                    detail={personalDetail()}
                    name={personalSummary()?.name ?? null}
                    phone={phone()}
                    failed={!!session().detailError()}
                  />
                </div>
              }
            >
              <div class="px-4 pt-3 pb-2 shrink-0">
                <Segmented
                  mode="tabs"
                  size="sm"
                  fill
                  label="Group info sections"
                  class="w-full"
                  options={[
                    {
                      value: 'members' as const,
                      label: memberCount() !== null ? `Members (${memberCount()})` : 'Members'
                    },
                    { value: 'info' as const, label: 'Info' }
                  ]}
                  value={infoTab()}
                  onChange={setInfoTab}
                />
              </div>
              <Show
                when={infoTab() === 'members'}
                fallback={
                  <div role="tabpanel" aria-label="Info" class="flex-1 min-h-0 overflow-y-auto">
                    <GroupChatInfo
                      detail={groupDetail()}
                      failed={!!session().detailError()}
                      parent={parent()}
                      onOpenParent={() => {
                        const p = parent();
                        if (p?.listed) {
                          openChat(
                            { accountId: chat().accountId, jid: p.jid },
                            { paneId: props.pane.id }
                          );
                        }
                      }}
                    />
                  </div>
                }
              >
                <div role="tabpanel" aria-label="Members" class="flex-1 min-h-0 flex flex-col">
                  <div class="px-4 pb-2.5 border-b border-border">
                    <div class="search-input-wrap min-w-0">
                      <Search size={14} class="search-icon" />
                      <input
                        type="search"
                        placeholder="Filter members by name or number"
                        aria-label="Filter members"
                        class="search-input w-full!"
                        value={memberFilter()}
                        onInput={(e) => setMemberFilter(e.currentTarget.value)}
                      />
                    </div>
                  </div>
                  <GroupChatMembers
                    detail={groupDetail()}
                    filter={memberFilter()}
                    failed={!!session().detailError()}
                  />
                </div>
              </Show>
            </Show>
          </Show>
        </aside>
      </div>

      <Show when={chatDrop.zone()}>{(zone) => <ChatDropOverlay zone={zone()} splittable />}</Show>
    </section>
  );
}
