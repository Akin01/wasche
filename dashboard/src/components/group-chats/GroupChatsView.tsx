import { Show } from 'solid-js';
import { MessagesSquare, PanelLeftOpen, RefreshCw } from '../../icons';
import {
  accounts,
  fetchGroupChats,
  groupChats,
  groupChatsLoaded,
  groupChatsRefreshing,
  selectedGroupChat,
  switchView
} from '../store';
import { getAccountStatusState } from '../types';
import { createResizablePanel } from '../resizablePanel';
import { groupTitle } from './format';
import GroupChatTree from './GroupChatTree';
import GroupChatDetail from './GroupChatDetail';

/**
 * Group Chats page: the linked numbers' group tree beside the open group. Above 900 px the tree
 * is a side panel: drag or arrow-key resizable, collapsible to a rail. At 900 px and below only
 * one pane shows: the tree, or the open group with a Back button.
 */
export default function GroupChatsView() {
  const anyConnected = () =>
    accounts().some((a) => getAccountStatusState(a.status) === 'Connected');

  const panel = createResizablePanel({
    widthKey: 'wasche_group_chat_panel_width',
    collapsedKey: 'wasche_group_chat_panel_collapsed',
    min: 220,
    max: 480,
    initial: 284,
    contentMin: 420,
    wideQuery: '(min-width: 901px)'
  });
  /** Collapsing applies to the side-by-side layout; a single pane always shows the tree. */
  const collapsed = () => panel.collapsed() && panel.wide();
  const openTitle = () => {
    const sel = selectedGroupChat();
    const g = sel && groupChats().find((c) => c.account_id === sel.accountId && c.jid === sel.jid);
    return g ? groupTitle(g) : 'Group chats';
  };

  return (
    <div ref={panel.containerRef} class="flex-1 min-h-0 flex gap-4 min-[901px]:gap-0">
      {/* Panel slot: its width slides between the rail and the panel; the layers share one grid cell. */}
      <div
        class={`shrink-0 min-h-0 flex max-[900px]:w-full ${
          selectedGroupChat() ? 'max-[900px]:hidden' : ''
        } min-[901px]:grid min-[901px]:grid-cols-1 min-[901px]:grid-rows-[minmax(0,1fr)] min-[901px]:overflow-x-clip min-[901px]:w-(--slot-w) ${
          panel.resizing()
            ? ''
            : 'min-[901px]:transition-[width] min-[901px]:duration-280 min-[901px]:ease-[cubic-bezier(0.2,0,0,1)] motion-reduce:transition-none'
        }`}
        style={{ '--slot-w': `${panel.slotWidth()}px` }}
      >
        <Show when={collapsed() || panel.animating()}>
          {/* Collapsed: a slim rail beside the open group. */}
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
              aria-label="Expand group list"
              aria-expanded="false"
              aria-controls="group-chat-panel"
              title="Expand group list"
              onClick={() => panel.setCollapsed(false)}
            >
              <PanelLeftOpen size={15} />
            </button>
            <span class="text-xs text-text-muted truncate max-h-60 py-1 [writing-mode:vertical-rl] rotate-180">
              {openTitle()}
            </span>
          </div>
        </Show>

        <Show when={!collapsed() || panel.animating()}>
          {/* Fixed width while the slot narrows, so the tree clips instead of rewrapping. */}
          <div
            ref={panel.panelRef}
            inert={collapsed()}
            class={`flex flex-1 min-h-0 min-w-0 min-[901px]:[grid-area:1/1] transition-opacity duration-200 starting:opacity-0 ${
              collapsed() ? 'opacity-0' : 'opacity-100 delay-60'
            }`}
            style={{ '--panel-w': `${panel.width()}px` }}
          >
            <GroupChatTree
              id="group-chat-panel"
              class="max-[900px]:flex-1 max-[900px]:w-full min-[901px]:shrink-0 min-[901px]:w-(--panel-w)"
              onCollapse={() => panel.setCollapsed(true)}
            />

            {/* Resize handle: drag, or focus it and use arrow keys (Shift for bigger steps). */}
            <div
              role="separator"
              tabindex="0"
              aria-orientation="vertical"
              aria-label="Resize group list"
              aria-controls="group-chat-panel"
              aria-valuemin={panel.min}
              aria-valuemax={panel.max()}
              aria-valuenow={panel.width()}
              title="Drag to resize, double-click to reset"
              class="group/handle hidden min-[901px]:flex w-4 shrink-0 self-stretch justify-center cursor-col-resize outline-none touch-none"
              onPointerDown={panel.startResize}
              onKeyDown={panel.onResizeKey}
            >
              <span
                class={`w-0.5 h-full rounded-full transition-colors ${
                  panel.resizing()
                    ? 'bg-accent'
                    : 'bg-transparent group-hover/handle:bg-border-light group-focus-visible/handle:bg-accent'
                }`}
              />
            </div>
          </div>
        </Show>
      </div>

      <Show
        when={selectedGroupChat()}
        fallback={
          <section class="card flex-1 min-w-0 flex items-center justify-center p-8 max-[900px]:hidden">
            <div class="max-w-xs text-center space-y-3">
              <div class="w-11 h-11 mx-auto rounded-xl bg-[#202c33] border border-border-light flex items-center justify-center text-accent">
                <MessagesSquare size={20} />
              </div>
              <Show
                when={accounts().length > 0 || groupChats().length > 0}
                fallback={
                  <>
                    <h2 class="text-sm font-semibold text-text-main">No linked numbers</h2>
                    <p class="text-xs text-text-muted leading-relaxed">
                      Group chats show up here once a WhatsApp number is linked.
                    </p>
                    <button
                      type="button"
                      class="btn-secondary h-8 px-3 text-xs font-medium rounded-lg cursor-pointer"
                      onClick={() => switchView('devices')}
                    >
                      Go to Devices
                    </button>
                  </>
                }
              >
                <Show
                  when={groupChats().length > 0 || !groupChatsLoaded()}
                  fallback={
                    <>
                      <h2 class="text-sm font-semibold text-text-main">No group chats yet</h2>
                      <p class="text-xs text-text-muted leading-relaxed">
                        {anyConnected()
                          ? 'Load the groups your linked numbers take part in from WhatsApp.'
                          : 'Connect a linked number to load its group chats.'}
                      </p>
                      <button
                        type="button"
                        class="btn-secondary h-8 px-3 text-xs font-medium rounded-lg cursor-pointer inline-flex items-center gap-1.5 disabled:opacity-50 disabled:cursor-default"
                        disabled={!anyConnected() || groupChatsRefreshing()}
                        onClick={() => fetchGroupChats(true)}
                      >
                        <RefreshCw size={13} class={groupChatsRefreshing() ? 'animate-spin' : ''} />
                        Refresh from WhatsApp
                      </button>
                    </>
                  }
                >
                  <h2 class="text-sm font-semibold text-text-main">Select a group chat</h2>
                  <p class="text-xs text-text-muted leading-relaxed">
                    Pick a group on the left to read its stored history, see its members and send
                    messages to it.
                  </p>
                </Show>
              </Show>
            </div>
          </section>
        }
      >
        {(sel) => (
          // Phones: the open group goes edge to edge under the app header.
          <GroupChatDetail
            chat={sel()}
            class="flex-1 min-w-0 max-sm:-m-4 max-sm:rounded-none! max-sm:border-x-0! max-sm:border-b-0!"
          />
        )}
      </Show>
    </div>
  );
}
