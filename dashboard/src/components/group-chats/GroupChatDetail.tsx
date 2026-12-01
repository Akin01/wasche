import { createSignal, Match, Show, Switch } from 'solid-js';
import { AlertTriangle, ArrowLeft, FileUp, RefreshCw, Search } from '../../icons';
import {
  fetchGroupChatDetail,
  groupChatDetail,
  groupChatDetailError,
  groupChatDetailLoading,
  groupChats,
  pollGroupChatMessages,
  selectGroupChat,
  type GroupChatRef
} from '../store';
import Segmented from '../Segmented';
import { groupTitle, initials, ROLE_BADGE, ROLE_LABEL } from './format';
import GroupChatMessages from './GroupChatMessages';
import GroupChatComposer from './GroupChatComposer';
import GroupChatMembers from './GroupChatMembers';
import GroupChatInfo from './GroupChatInfo';
import GroupChatAvatar from './GroupChatAvatar';

type Tab = 'chat' | 'members' | 'info';

/** Group avatar, initials when the group has none. */
function GroupAvatar(props: { chat: GroupChatRef; name: string }) {
  return (
    <GroupChatAvatar
      chat={props.chat}
      size={40}
      class="border border-border-light"
      fallback={
        <div
          aria-hidden="true"
          class="w-10 h-10 shrink-0 rounded-full bg-[#202c33] border border-border-light flex items-center justify-center text-xs font-bold text-accent"
        >
          {initials(props.name)}
        </div>
      }
    />
  );
}

const HEADER_ICON_BTN =
  'w-10 h-10 p-0! shrink-0 rounded-lg! flex items-center justify-center bg-[#202c33]! border! border-border-light! text-[#d1d7db]! hover:text-text-main! hover:bg-[#2a3942]! disabled:opacity-40 disabled:cursor-not-allowed cursor-pointer outline-none focus-visible:ring-2 focus-visible:ring-accent/70';

/** The open group: header, Chat / Members / Info tabs and the composer. */
export default function GroupChatDetail(props: { chat: GroupChatRef; class?: string }) {
  const [tab, setTab] = createSignal<Tab>('chat');
  const [memberFilter, setMemberFilter] = createSignal('');

  // Files dragged over the chat: the composer stages them on drop. The depth counter keeps the
  // overlay up while the pointer crosses child elements, which each fire enter/leave.
  let stageDrop: ((files: File[]) => void) | undefined;
  let dragDepth = 0;
  const [dragging, setDragging] = createSignal(false);
  const carriesFiles = (e: DragEvent) => !!e.dataTransfer?.types.includes('Files');
  const canDrop = () => !!stageDrop && !detail()?.send_block_reason;
  const endDrag = () => {
    dragDepth = 0;
    setDragging(false);
  };

  /** Full metadata once loaded; until then the list entry, so the header shows at once. */
  const summary = () => {
    const d = groupChatDetail();
    if (d && d.jid === props.chat.jid && d.account_id === props.chat.accountId) return d;
    return groupChats().find(
      (g) => g.jid === props.chat.jid && g.account_id === props.chat.accountId
    );
  };
  const detail = () => {
    const d = groupChatDetail();
    return d && d.jid === props.chat.jid && d.account_id === props.chat.accountId ? d : null;
  };
  const title = () => {
    const s = summary();
    return s ? groupTitle(s) : props.chat.jid;
  };
  const memberCount = () => detail()?.participants.length ?? summary()?.participant_count ?? null;
  const connected = () => detail()?.connected ?? true;
  const role = () => summary()?.self_role;

  const refresh = () => {
    fetchGroupChatDetail(props.chat, true);
    pollGroupChatMessages();
  };

  const back = () => {
    // Opened from the list: going back keeps browser history in step.
    if (window.history.state?.fromList) window.history.back();
    else selectGroupChat(null);
  };

  const parent = () => {
    const d = detail();
    if (!d?.parent_jid) return null;
    const jid = d.parent_jid;
    const listed = groupChats().find((g) => g.jid === jid && g.account_id === d.account_id);
    return { jid, name: d.parent_subject || (listed ? groupTitle(listed) : jid), listed: !!listed };
  };

  const memberSearch = (cls: string) => (
    <div class={`search-input-wrap min-w-0 ${cls}`}>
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
  );

  return (
    <section
      aria-label={title()}
      class={`card flex flex-col min-h-0 overflow-hidden ${props.class ?? ''}`}
    >
      {/* Header */}
      <div class="flex items-center gap-3 px-5 py-3.5 max-[900px]:px-3 max-[900px]:py-3 border-b border-border">
        <button
          type="button"
          class={`${HEADER_ICON_BTN} min-[901px]:hidden!`}
          aria-label="Back to group chats"
          title="Back to group chats"
          onClick={back}
        >
          <ArrowLeft size={16} />
        </button>
        <div class="max-[900px]:hidden">
          <GroupAvatar chat={props.chat} name={title()} />
        </div>
        <div class="flex-1 min-w-0">
          <div class="flex items-center gap-2 min-w-0">
            <h2 class="text-base max-[900px]:text-[15px] font-bold text-text-main truncate leading-[22px]">
              {title()}
            </h2>
            <Show when={role() === 'admin' || role() === 'superadmin'}>
              <span class={`${ROLE_BADGE[role()!]} shrink-0`}>{ROLE_LABEL[role()!]}</span>
            </Show>
            <Show when={summary()?.left_at}>
              <span class={`${ROLE_BADGE.left} shrink-0`}>Left</span>
            </Show>
            <Show when={!connected()}>
              <span class={`${ROLE_BADGE.offline} shrink-0`}>Offline</span>
            </Show>
          </div>
          <p class="text-[11px] leading-[14px] text-text-muted truncate mt-[3px] tabular-nums">
            {props.chat.accountId}
            <Show when={memberCount() !== null}>
              {' · '}
              {memberCount()} member{memberCount() === 1 ? '' : 's'}
            </Show>
            <span class="max-[900px]:hidden" title={props.chat.jid}>
              {' · '}
              <span class="font-mono">{props.chat.jid}</span>
            </span>
          </p>
        </div>
        <button
          type="button"
          class={`${HEADER_ICON_BTN} min-[901px]:w-auto! min-[901px]:h-8! min-[901px]:px-2.5! min-[901px]:gap-1.5! min-[901px]:text-xs! min-[901px]:font-semibold! min-[901px]:text-text-main!`}
          aria-label="Refresh group details"
          title={
            connected()
              ? 'Fetch the latest details and messages'
              : `${props.chat.accountId} is offline; showing cached details`
          }
          disabled={!connected() || groupChatDetailLoading()}
          onClick={refresh}
        >
          <RefreshCw size={13} class={groupChatDetailLoading() ? 'animate-spin' : ''} />
          <span class="max-[900px]:hidden">Refresh</span>
        </button>
      </div>

      {/* Tabs */}
      <div class="flex items-center justify-between gap-3 px-5 py-2.5 max-[900px]:px-3 bg-sidebar border-b border-border">
        <Segmented
          mode="tabs"
          size="md"
          label="Group chat sections"
          class="max-sm:flex-1 max-sm:*:flex-1"
          options={[
            { value: 'chat' as const, label: 'Chat' },
            {
              value: 'members' as const,
              label: memberCount() !== null ? `Members (${memberCount()})` : 'Members'
            },
            { value: 'info' as const, label: 'Info' }
          ]}
          value={tab()}
          onChange={setTab}
        />
        <Switch>
          <Match when={tab() === 'members'}>
            <div class="max-[900px]:hidden min-w-0">{memberSearch('w-56')}</div>
          </Match>
          <Match when={tab() === 'info' && parent()}>
            {(p) => (
              <button
                type="button"
                class="max-sm:hidden! p-0! border-none! bg-transparent! text-[11px]! font-bold! text-info! hover:underline disabled:no-underline disabled:cursor-not-allowed truncate cursor-pointer outline-none focus-visible:ring-2 focus-visible:ring-accent/70 rounded"
                disabled={!p().listed}
                title={p().listed ? 'Open the community' : undefined}
                onClick={() => selectGroupChat({ accountId: props.chat.accountId, jid: p().jid })}
              >
                Community: {p().name}
              </button>
            )}
          </Match>
        </Switch>
      </div>

      {/* Metadata problems */}
      <Show when={groupChatDetailError() || detail()?.fetch_error}>
        {(err) => (
          <div
            role="alert"
            class="flex items-center gap-2.5 px-5 py-2 max-[900px]:px-3 bg-warning-dim border-b border-border text-xs text-warning"
          >
            <AlertTriangle size={14} class="shrink-0" />
            <span class="flex-1 min-w-0 truncate" title={err()}>
              {detail() ? 'Showing cached details. ' : "Couldn't load the group details. "}
              {err()}
            </span>
            <button
              type="button"
              class="btn-secondary h-7! px-2.5! text-xs! font-medium rounded-md shrink-0 cursor-pointer disabled:opacity-50"
              disabled={groupChatDetailLoading() || (!!detail() && !connected())}
              onClick={() => fetchGroupChatDetail(props.chat, !!detail())}
            >
              Retry
            </button>
          </div>
        )}
      </Show>

      <Switch>
        <Match when={tab() === 'chat'}>
          <div
            role="tabpanel"
            aria-label="Chat"
            class="relative flex-1 min-h-0 flex flex-col"
            onDragEnter={(e) => {
              if (!carriesFiles(e)) return;
              e.preventDefault();
              dragDepth++;
              setDragging(true);
            }}
            onDragOver={(e) => {
              if (!carriesFiles(e)) return;
              e.preventDefault();
              e.dataTransfer!.dropEffect = canDrop() ? 'copy' : 'none';
            }}
            onDragLeave={(e) => {
              if (carriesFiles(e) && --dragDepth <= 0) endDrag();
            }}
            onDrop={(e) => {
              if (!carriesFiles(e)) return;
              e.preventDefault();
              endDrag();
              if (canDrop()) stageDrop!(Array.from(e.dataTransfer!.files));
            }}
          >
            <GroupChatMessages chat={props.chat} />
            <Show when={`${props.chat.accountId}\n${props.chat.jid}`} keyed>
              <GroupChatComposer
                chat={props.chat}
                title={title()}
                detail={detail()}
                bindDrop={(stage) => {
                  stageDrop = stage;
                  return () => {
                    if (stageDrop === stage) stageDrop = undefined;
                  };
                }}
              />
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
        </Match>
        <Match when={tab() === 'members'}>
          <div role="tabpanel" aria-label="Members" class="flex-1 min-h-0 flex flex-col">
            <div class="min-[901px]:hidden flex items-center gap-3 px-3 py-3 border-b border-border">
              {memberSearch('flex-1')}
            </div>
            <GroupChatMembers detail={detail()} filter={memberFilter()} />
          </div>
        </Match>
        <Match when={tab() === 'info'}>
          <div role="tabpanel" aria-label="Info" class="flex-1 min-h-0 overflow-y-auto">
            <GroupChatInfo detail={detail()} />
          </div>
        </Match>
      </Switch>
    </section>
  );
}
