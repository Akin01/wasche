import { Dialog } from '@kobalte/core/dialog';
import { createMemo, createSignal, Match, Show, Switch } from 'solid-js';
import { AlertTriangle, Download, RefreshCw, X } from '../../icons';
import { chatMediaUrl, type ChatRef } from '../store';
import type { ChatMessage } from '../types';
import { formatTime } from './format';

/**
 * Full-size view of a chat message's photo or video. The original (the HD file of one sent in
 * HD) is downloaded from WhatsApp on first open and cached by the daemon; the stored thumbnail
 * shows until it arrives.
 */
export default function ChatMediaViewer(props: {
  chat: ChatRef;
  message: ChatMessage | null;
  sender: string;
  /** The message is a photo or video sent in HD. */
  hd: boolean;
  onClose: () => void;
}) {
  const [loaded, setLoaded] = createSignal<string | null>(null);
  const [failed, setFailed] = createSignal<string | null>(null);
  /** The open message and its sender, kept while the dialog closes so it does not redraw empty. */
  const shown = createMemo<{ message: ChatMessage; sender: string } | undefined>((prev) =>
    props.message ? { message: props.message, sender: props.sender } : prev
  );
  const src = () => {
    const m = shown()?.message;
    return m ? chatMediaUrl(props.chat, m.message_id, 'media') : '';
  };
  const isVideo = () => shown()?.message.kind === 'video';

  return (
    <Dialog open={!!props.message} onOpenChange={(open) => !open && props.onClose()}>
      <Dialog.Portal>
        {/* A dialog part with a CSS animation stays mounted for that animation's length after
            closing, so an animated overlay and a still content left ~100 ms apart and the dialog
            flickered. Neither animates now, so both unmount together; the wrapper, which leaves
            with them, draws the backdrop and the fade-in. */}
        <Dialog.Overlay class="fixed inset-0 z-50" />
        <div class="fixed inset-0 z-50 flex flex-col pointer-events-none bg-black/90 animate-fade">
          <Dialog.Content class="pointer-events-auto flex-1 min-h-0 flex flex-col outline-none">
            <header class="shrink-0 flex items-center gap-3 px-4 py-3 max-sm:px-3">
              <div class="flex-1 min-w-0">
                <Dialog.Title class="m-0 text-sm font-semibold text-text-main truncate">
                  {shown()?.sender}
                </Dialog.Title>
                <Dialog.Description class="m-0 flex items-center gap-2 text-xs text-text-muted tabular-nums">
                  <Show when={shown()}>{(s) => formatTime(s().message.timestamp_ms)}</Show>
                  <Show when={props.hd}>
                    <span
                      role="img"
                      aria-label={isVideo() ? 'HD video' : 'HD photo'}
                      title={isVideo() ? 'HD video' : 'HD photo'}
                      class="px-1.5 h-4 rounded-[4px] border border-white/30 text-[11px] font-bold text-white flex items-center"
                    >
                      HD
                    </span>
                  </Show>
                </Dialog.Description>
              </div>
              <Show when={failed() !== src()}>
                <a
                  href={src()}
                  download
                  aria-label="Download original"
                  title="Download original"
                  class="focus-ring w-9 h-9 shrink-0 rounded-full flex items-center justify-center text-[#d1d7db] hover:text-text-main hover:bg-white/10 transition-colors"
                >
                  <Download size={18} />
                </a>
              </Show>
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
                    <p class="text-sm text-text-main">This file isn't available here.</p>
                    <p class="text-xs text-text-muted leading-relaxed">
                      WhatsApp no longer has it on its servers, and the phone didn't send it again.
                      If the phone was offline, try again once it is online; otherwise open it in
                      WhatsApp on the phone.
                    </p>
                  </div>
                </Match>
                <Match when={isVideo()}>
                  <video
                    src={src()}
                    poster={
                      shown()
                        ? chatMediaUrl(props.chat, shown()!.message.message_id, 'preview')
                        : undefined
                    }
                    controls
                    autoplay
                    playsinline
                    class="w-[min(100%,56rem)] max-h-[calc(100vh-7rem)] rounded-lg bg-black object-contain"
                    onError={() => setFailed(src())}
                  />
                </Match>
                <Match when={true}>
                  <div class="relative max-w-full max-h-full flex items-center justify-center">
                    <Show when={loaded() !== src()}>
                      <span class="absolute inset-0 flex items-center justify-center text-text-muted">
                        <RefreshCw size={20} class="animate-spin" aria-label="Loading original" />
                      </span>
                    </Show>
                    <img
                      src={src()}
                      alt={shown()?.message.body || 'Photo'}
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

            <Show when={shown()?.message.body}>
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
