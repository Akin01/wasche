import { Dialog } from '@kobalte/core/dialog';
import { createMemo, createSignal, Show } from 'solid-js';
import { ChevronLeft, ChevronRight, Download, X } from '../../icons';
import type { AttachmentInfo } from '../types';
import { formatBytes, isHdPhoto } from '../modals/shared';

/**
 * Full-size view of the campaign's attached photos, opened from the message preview. Arrow keys
 * or the side buttons step through the album; Escape, the close button or a click beside the
 * photo closes it.
 */
export default function AttachmentViewer(props: {
  images: AttachmentInfo[];
  /** The photo shown, or null when closed. */
  index: number | null;
  onIndex: (index: number) => void;
  onClose: () => void;
  /** Where focus goes back when the viewer closes: the thumbnail it was opened from. */
  returnFocus?: () => HTMLElement | null;
}) {
  /** The open photo, kept while the dialog closes so it does not redraw empty. */
  const shown = createMemo<{ image: AttachmentInfo; index: number } | undefined>((prev) => {
    const i = props.index;
    const image = i === null ? undefined : props.images[i];
    return image && i !== null ? { image, index: i } : prev;
  });
  const [size, setSize] = createSignal<{ src: string; w: number; h: number } | null>(null);
  const count = () => props.images.length;
  const step = (by: number) => {
    const s = shown();
    if (!s || count() < 2) return;
    props.onIndex((s.index + by + count()) % count());
  };
  const navButton =
    'pointer-events-auto w-10 h-10 shrink-0 rounded-full justify-center border-none bg-white/10 p-0 text-white hover:bg-white/20 focus-ring';

  return (
    <Dialog
      open={props.index !== null && props.images[props.index] !== undefined}
      onOpenChange={(open) => !open && props.onClose()}
    >
      <Dialog.Portal>
        <Dialog.Overlay class="fixed inset-0 z-50" />
        <div class="fixed inset-0 z-50 flex flex-col pointer-events-none bg-black/90 animate-fade">
          <Dialog.Content
            class="pointer-events-auto flex-1 min-h-0 flex flex-col outline-none"
            onCloseAutoFocus={(e: Event) => {
              e.preventDefault();
              props.returnFocus?.()?.focus();
            }}
            onKeyDown={(e: KeyboardEvent) => {
              if (e.key === 'ArrowRight') step(1);
              else if (e.key === 'ArrowLeft') step(-1);
            }}
          >
            <header class="shrink-0 flex items-center gap-3 px-4 py-3 max-sm:px-3">
              <div class="flex-1 min-w-0">
                <Dialog.Title class="m-0 text-sm font-semibold text-text-main truncate">
                  {shown()?.image.file_name}
                </Dialog.Title>
                <Dialog.Description class="m-0 flex items-center gap-2 text-xs text-text-muted tabular-nums">
                  <Show when={count() > 1}>
                    <span>
                      {(shown()?.index ?? 0) + 1} of {count()}
                    </span>
                    <span aria-hidden="true">&bull;</span>
                  </Show>
                  <span>{formatBytes(shown()?.image.file_size ?? 0)}</span>
                  <Show
                    when={(() => {
                      const s = size();
                      return s && s.src === shown()?.image.url ? s : undefined;
                    })()}
                  >
                    {(s) => (
                      <>
                        <span aria-hidden="true">&bull;</span>
                        <span>
                          {s().w} × {s().h}
                        </span>
                        <Show when={isHdPhoto(s().w, s().h)}>
                          <span
                            role="img"
                            aria-label="Sent in HD"
                            class="px-1.5 h-4 rounded-[4px] border border-white/30 text-[11px] font-bold text-white flex items-center"
                          >
                            HD
                          </span>
                        </Show>
                      </>
                    )}
                  </Show>
                </Dialog.Description>
              </div>
              <a
                href={shown()?.image.url}
                download={shown()?.image.file_name}
                aria-label="Download photo"
                title="Download photo"
                class="focus-ring w-9 h-9 shrink-0 rounded-full flex items-center justify-center text-text-secondary hover:text-text-main hover:bg-white/10 transition-colors"
              >
                <Download size={18} />
              </a>
              <Dialog.CloseButton
                aria-label="Close preview"
                class="focus-ring w-9 h-9 shrink-0 justify-center border-none bg-transparent p-0"
              >
                <X size={20} />
              </Dialog.CloseButton>
            </header>

            <div
              class="flex-1 min-h-0 flex items-center justify-center gap-3 px-4 pb-4 max-sm:px-2"
              onClick={(e) => e.target === e.currentTarget && props.onClose()}
            >
              <Show when={count() > 1}>
                <button
                  type="button"
                  class={navButton}
                  aria-label="Previous photo"
                  onClick={() => step(-1)}
                >
                  <ChevronLeft size={20} />
                </button>
              </Show>
              <img
                src={shown()?.image.url}
                alt={shown()?.image.file_name ?? 'Photo'}
                class="min-w-0 max-w-full max-h-[calc(100vh-7rem)] object-contain rounded-lg"
                onLoad={(e) =>
                  setSize({
                    src: e.currentTarget.getAttribute('src') ?? '',
                    w: e.currentTarget.naturalWidth,
                    h: e.currentTarget.naturalHeight
                  })
                }
              />
              <Show when={count() > 1}>
                <button
                  type="button"
                  class={navButton}
                  aria-label="Next photo"
                  onClick={() => step(1)}
                >
                  <ChevronRight size={20} />
                </button>
              </Show>
            </div>
          </Dialog.Content>
        </div>
      </Dialog.Portal>
    </Dialog>
  );
}
