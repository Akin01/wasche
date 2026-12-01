import { Dialog } from '@kobalte/core/dialog';
import { createSignal, Match, Show, Switch } from 'solid-js';
import { AlertTriangle, Download, RefreshCw, X } from '../../icons';
import { groupChatMediaUrl, type GroupChatRef } from '../store';
import type { ChatMessage } from '../types';
import { formatTime } from './format';

/**
 * Full-size view of a group message's photo or video. The original is downloaded from WhatsApp
 * on first open (and cached by the daemon); the stored thumbnail shows until it arrives.
 */
export default function GroupChatMediaViewer(props: {
  chat: GroupChatRef;
  message: ChatMessage | null;
  sender: string;
  onClose: () => void;
}) {
  const [loaded, setLoaded] = createSignal<string | null>(null);
  const [failed, setFailed] = createSignal<string | null>(null);
  const src = () =>
    props.message ? groupChatMediaUrl(props.chat, props.message.message_id, 'media') : '';
  const isVideo = () => props.message?.kind === 'video';

  return (
    <Dialog open={!!props.message} onOpenChange={(open) => !open && props.onClose()}>
      <Dialog.Portal>
        <Dialog.Overlay class="fixed inset-0 z-50 bg-black/90 animate-fade" />
        <div class="fixed inset-0 z-50 flex flex-col pointer-events-none">
          <Dialog.Content class="pointer-events-auto flex-1 min-h-0 flex flex-col outline-none">
            <header class="shrink-0 flex items-center gap-3 px-4 py-3 max-sm:px-3">
              <div class="flex-1 min-w-0">
                <Dialog.Title class="m-0 text-sm font-semibold text-text-main truncate">
                  {props.sender}
                </Dialog.Title>
                <Dialog.Description class="m-0 text-xs text-text-muted font-mono">
                  <Show when={props.message}>{(m) => formatTime(m().timestamp_ms)}</Show>
                </Dialog.Description>
              </div>
              <a
                href={src()}
                download
                aria-label="Download original"
                title="Download original"
                class="focus-ring w-9 h-9 shrink-0 rounded-full flex items-center justify-center text-[#d1d7db] hover:text-text-main hover:bg-white/10 transition-colors"
              >
                <Download size={18} />
              </a>
              <Dialog.CloseButton
                aria-label="Close preview"
                class="focus-ring w-9 h-9 shrink-0 rounded-full flex items-center justify-center text-[#d1d7db] hover:text-text-main hover:bg-white/10 transition-colors cursor-pointer border-none! bg-transparent! p-0!"
              >
                <X size={20} />
              </Dialog.CloseButton>
            </header>

            <div
              class="flex-1 min-h-0 flex items-center justify-center px-4 pb-4 max-sm:px-0"
              onClick={(e) => e.target === e.currentTarget && props.onClose()}
            >
              <Switch>
                <Match when={failed() === src()}>
                  <div role="alert" class="max-w-xs text-center space-y-2 px-4">
                    <AlertTriangle size={22} class="mx-auto text-warning" />
                    <p class="text-sm text-text-main">Couldn't load the original.</p>
                    <p class="text-xs text-text-muted leading-relaxed">
                      WhatsApp may have removed it from its servers and the phone didn't upload it
                      again. Keep the phone online and try later.
                    </p>
                  </div>
                </Match>
                <Match when={isVideo()}>
                  <video
                    src={src()}
                    poster={props.message?.thumbnail ?? undefined}
                    controls
                    autoplay
                    playsinline
                    class="w-[min(100%,56rem)] max-h-[calc(100vh-7rem)] rounded-lg bg-black object-contain"
                    onError={() => setFailed(src())}
                  />
                </Match>
                <Match when={true}>
                  <div class="relative max-w-full max-h-full flex items-center justify-center">
                    <Show when={loaded() !== src() && props.message?.thumbnail}>
                      {(thumb) => (
                        <img
                          src={thumb()}
                          alt=""
                          aria-hidden="true"
                          class="absolute inset-0 w-full h-full object-contain blur-sm opacity-60"
                        />
                      )}
                    </Show>
                    <Show when={loaded() !== src()}>
                      <span class="absolute inset-0 flex items-center justify-center text-text-muted">
                        <RefreshCw size={20} class="animate-spin" aria-label="Loading original" />
                      </span>
                    </Show>
                    <img
                      src={src()}
                      alt={props.message?.body || 'Photo'}
                      class={`relative max-w-full max-h-[calc(100vh-7rem)] object-contain rounded-lg transition-opacity duration-150 ${
                        loaded() === src() ? 'opacity-100' : 'opacity-0 min-w-48 min-h-48'
                      }`}
                      onLoad={() => setLoaded(src())}
                      onError={() => setFailed(src())}
                    />
                  </div>
                </Match>
              </Switch>
            </div>

            <Show when={props.message?.body}>
              {(caption) => (
                <p class="shrink-0 max-h-28 overflow-y-auto px-6 pb-5 text-center text-[13px] leading-[18px] text-text-main whitespace-pre-wrap break-words">
                  {caption()}
                </p>
              )}
            </Show>
          </Dialog.Content>
        </div>
      </Dialog.Portal>
    </Dialog>
  );
}
