import { Show } from 'solid-js';
import { MessagesSquare, RefreshCw } from '../../icons';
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
import GroupChatTree from './GroupChatTree';
import GroupChatDetail from './GroupChatDetail';

/**
 * Group Chats page: the linked numbers' group tree beside the open group. At 900 px and below
 * only one pane shows: the tree, or the open group with a Back button.
 */
export default function GroupChatsView() {
  const anyConnected = () =>
    accounts().some((a) => getAccountStatusState(a.status) === 'Connected');

  return (
    <div class="flex-1 min-h-0 flex gap-4">
      <GroupChatTree
        class={`shrink-0 w-[260px] min-[1180px]:w-[284px] max-[900px]:w-full ${
          selectedGroupChat() ? 'max-[900px]:hidden' : ''
        }`}
      />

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
