import { Match, Show, Switch } from 'solid-js';
import { MessagesSquare, PanelLeftOpen, RefreshCw } from '../../icons';
import {
  accounts,
  chatsLoaded,
  chatsRefreshing,
  chatTab,
  fetchChats,
  groupChats,
  personalChats,
  selectedChat,
  switchView
} from '../store';
import { getAccountStatusState } from '../types';
import { createResizablePanel } from '../resizablePanel';
import PanelResizeHandle from '../PanelResizeHandle';
import { groupTitle, personalTitle } from './format';
import ChatTree from './ChatTree';
import ChatDetail from './ChatDetail';
import ChatAvatar, { avatarMissing } from './ChatAvatar';

const EMPTY_BTN = 'btn-secondary h-8 px-3 text-xs font-medium rounded-lg cursor-pointer';

/**
 * Chats page: the linked numbers' group or personal chats beside the open chat. Above 900 px the
 * list is a side panel: drag or arrow-key resizable, collapsible to a rail. At 900 px and below
 * only one pane shows: the list, or the open chat with a Back button.
 */
export default function ChatsView() {
  const anyConnected = () =>
    accounts().some((a) => getAccountStatusState(a.status) === 'Connected');

  const panel = createResizablePanel({
    widthKey: 'wasche_chat_panel_width',
    collapsedKey: 'wasche_chat_panel_collapsed',
    min: 220,
    max: 480,
    initial: 284,
    contentMin: 420,
    wideQuery: '(min-width: 901px)'
  });
  /** Collapsing applies to the side-by-side layout; a single pane always shows the list. */
  const collapsed = () => panel.collapsed() && panel.wide();
  const openTitle = () => {
    const sel = selectedChat();
    if (!sel) return 'Chats';
    const same = (c: { account_id: string; jid: string }) =>
      c.account_id === sel.accountId && c.jid === sel.jid;
    if (chatTab() === 'group') {
      const g = groupChats().find(same);
      return g ? groupTitle(g) : 'Group chat';
    }
    const p = personalChats().find(same);
    return p ? personalTitle(p) : 'Personal chat';
  };

  return (
    <div ref={panel.containerRef} class="flex-1 min-h-0 flex gap-4 min-[901px]:gap-0">
      {/* Panel slot: its width slides between the rail and the panel; the layers share one grid cell. */}
      <div
        class={`shrink-0 min-h-0 flex max-[900px]:w-full ${
          selectedChat() ? 'max-[900px]:hidden' : ''
        } min-[901px]:grid min-[901px]:grid-cols-1 min-[901px]:grid-rows-[minmax(0,1fr)] min-[901px]:overflow-x-clip min-[901px]:w-(--slot-w) ${
          panel.resizing()
            ? ''
            : 'min-[901px]:transition-[width] min-[901px]:duration-280 min-[901px]:ease-[cubic-bezier(0.2,0,0,1)] motion-reduce:transition-none'
        }`}
        style={{ '--slot-w': `${panel.slotWidth()}px` }}
      >
        <Show when={collapsed() || panel.animating()}>
          {/* Collapsed: a slim rail beside the open chat. */}
          <div
            inert={!collapsed()}
            class={`card p-1.5 hidden min-[901px]:flex flex-col items-center gap-2 w-11 [grid-area:1/1] self-start transition-opacity duration-200 starting:opacity-0 ${
              collapsed() ? 'opacity-100 delay-80' : 'opacity-0'
            }`}
          >
            <button
              ref={panel.railToggleRef}
              type="button"
              class="w-8 h-8 p-0! shrink-0 rounded-md! flex items-center justify-center text-text-muted hover:text-text-main bg-transparent! hover:bg-[#2a3942]! border-none! cursor-pointer outline-none focus-visible:ring-2 focus-visible:ring-accent/70"
              aria-label="Expand chat list"
              aria-expanded="false"
              aria-controls="chat-panel"
              title="Expand chat list"
              onClick={() => panel.setCollapsed(false)}
            >
              <PanelLeftOpen size={15} />
            </button>
            {/* The open chat's photo, only when it has one (no placeholder in a 44 px rail). */}
            <Show when={selectedChat()}>
              {(chat) => (
                <Show when={!avatarMissing(chat())}>
                  <ChatAvatar
                    chat={chat()}
                    size={28}
                    fallback={null}
                    class="border border-border-light"
                  />
                </Show>
              )}
            </Show>
            <span class="text-xs text-text-muted truncate max-h-60 py-1 [writing-mode:vertical-rl] rotate-180">
              {openTitle()}
            </span>
          </div>
        </Show>

        <Show when={!collapsed() || panel.animating()}>
          {/* Fixed width while the slot narrows, so the list clips instead of rewrapping. */}
          <div
            ref={panel.panelRef}
            inert={collapsed()}
            class={`flex flex-1 min-h-0 min-w-0 min-[901px]:[grid-area:1/1] transition-opacity duration-200 starting:opacity-0 ${
              collapsed() ? 'opacity-0' : 'opacity-100 delay-60'
            }`}
            style={{ '--panel-w': `${panel.width()}px` }}
          >
            <ChatTree
              id="chat-panel"
              class="max-[900px]:flex-1 max-[900px]:w-full min-[901px]:shrink-0 min-[901px]:w-(--panel-w)"
              onCollapse={() => panel.setCollapsed(true)}
            />

            <PanelResizeHandle
              panel={panel}
              label="Resize chat list"
              controls="chat-panel"
              class="hidden min-[901px]:flex"
            />
          </div>
        </Show>
      </div>

      <Show
        when={selectedChat()}
        fallback={
          <section class="card flex-1 min-w-0 flex items-center justify-center p-8 max-[900px]:hidden">
            <div class="max-w-xs text-center space-y-3">
              <div class="w-11 h-11 mx-auto rounded-xl bg-[#202c33] border border-border-light flex items-center justify-center text-accent">
                <MessagesSquare size={20} />
              </div>
              <Switch>
                <Match
                  when={
                    accounts().length === 0 &&
                    groupChats().length === 0 &&
                    personalChats().length === 0
                  }
                >
                  <h2 class="text-sm font-semibold text-text-main">No linked numbers</h2>
                  <p class="text-xs text-text-muted leading-relaxed">
                    Chats show up here once a WhatsApp number is linked.
                  </p>
                  <button type="button" class={EMPTY_BTN} onClick={() => switchView('devices')}>
                    Go to Devices
                  </button>
                </Match>
                <Match when={chatTab() === 'group' && chatsLoaded() && groupChats().length === 0}>
                  <h2 class="text-sm font-semibold text-text-main">No group chats yet</h2>
                  <p class="text-xs text-text-muted leading-relaxed">
                    {anyConnected()
                      ? 'Load the groups your linked numbers take part in from WhatsApp.'
                      : 'Connect a linked number to load its group chats.'}
                  </p>
                  <button
                    type="button"
                    class={`${EMPTY_BTN} inline-flex items-center gap-1.5 disabled:opacity-50 disabled:cursor-not-allowed`}
                    disabled={!anyConnected() || chatsRefreshing()}
                    onClick={() => fetchChats(true)}
                  >
                    <RefreshCw size={13} class={chatsRefreshing() ? 'animate-spin' : ''} />
                    Refresh from WhatsApp
                  </button>
                </Match>
                <Match
                  when={chatTab() === 'personal' && chatsLoaded() && personalChats().length === 0}
                >
                  <h2 class="text-sm font-semibold text-text-main">No personal chats yet</h2>
                  <p class="text-xs text-text-muted leading-relaxed">
                    A chat with a person appears here once a message to or from them is stored: as
                    messages arrive on a linked number, or when the phone shares its chat history
                    after linking.
                  </p>
                  <Show when={!anyConnected()}>
                    <button type="button" class={EMPTY_BTN} onClick={() => switchView('devices')}>
                      Connect a number on Devices
                    </button>
                  </Show>
                </Match>
                <Match when={chatTab() === 'group'}>
                  <h2 class="text-sm font-semibold text-text-main">Select a group chat</h2>
                  <p class="text-xs text-text-muted leading-relaxed">
                    Pick a group on the left to read its stored history, see its members and send
                    messages to it.
                  </p>
                </Match>
                <Match when={chatTab() === 'personal'}>
                  <h2 class="text-sm font-semibold text-text-main">Select a personal chat</h2>
                  <p class="text-xs text-text-muted leading-relaxed">
                    Pick a person on the left to read your stored chat with them and send them
                    messages.
                  </p>
                </Match>
              </Switch>
            </div>
          </section>
        }
      >
        {(sel) => (
          // Phones: the open chat goes edge to edge under the app header.
          <ChatDetail
            chat={sel()}
            class="flex-1 min-w-0 max-sm:-m-4 max-sm:rounded-none! max-sm:border-x-0! max-sm:border-b-0!"
          />
        )}
      </Show>
    </div>
  );
}
