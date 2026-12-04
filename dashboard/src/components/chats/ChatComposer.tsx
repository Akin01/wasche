import { createEffect, createSignal, createUniqueId, For, onSettled, Show } from 'solid-js';
import {
  Check,
  Crop,
  FileText,
  Image as ImageIcon,
  Lock,
  Paperclip,
  Pencil,
  Play,
  RefreshCw,
  Scissors,
  Send,
  Smile,
  X
} from '../../icons';
import {
  sendChatMessage,
  setActiveModal,
  showToast,
  type ChatRef,
  type ChatSession
} from '../store';
import type { ChatDetail } from '../types';
import {
  EMOJIS,
  formatBytes,
  insertToken,
  readAttachmentFiles,
  releaseAttachment,
  toSendAttachments,
  trimStagedVideo,
  withEditedPhoto,
  type ModalAttachment
} from '../modals/shared';
import { sendBlockMessage } from './format';
import TipButton from '../TipButton';

const TOOL_BTN =
  'w-10 h-10 p-0! shrink-0 rounded-lg! flex items-center justify-center bg-[#202c33]! border! border-border-light! text-[#d1d7db]! hover:text-text-main! hover:bg-[#2a3942]! disabled:opacity-40 disabled:cursor-not-allowed aria-disabled:opacity-40 aria-disabled:cursor-not-allowed aria-disabled:hover:bg-[#202c33]! aria-disabled:hover:text-[#d1d7db]! cursor-pointer outline-none focus-visible:ring-2 focus-visible:ring-accent/70';

const STAGED_BTN =
  'w-7 h-7 p-0! shrink-0 rounded-md! flex items-center justify-center border-none! bg-transparent! text-text-muted! hover:text-text-main! hover:bg-[#2a3942]! cursor-pointer outline-none focus-visible:ring-2 focus-visible:ring-accent/70';

const SEND_BTN =
  'btn-accent h-10! px-3.5! @max-[480px]:w-10 @max-[480px]:px-0! rounded-[10px]! text-xs! font-semibold! gap-1.5! shrink-0 cursor-pointer disabled:opacity-50 disabled:cursor-not-allowed outline-none focus-visible:ring-2 focus-visible:ring-accent/70';
const attachmentKind = (a: ModalAttachment) =>
  a.sendAs === 'document'
    ? 'Document'
    : a.mimeType.startsWith('image/')
      ? 'Photo'
      : a.mimeType.startsWith('video/')
        ? 'Video'
        : a.mimeType.startsWith('audio/')
          ? 'Audio'
          : 'Document';

/**
 * Inline composer for the open chat: emoji, photo/video and document pickers, pasted and dropped
 * files, staged attachments (photos editable, videos trimmable) and Send. Replaced by a lock
 * banner when the number cannot send here. Editing an own message turns it into the edit bar:
 * the original text above, the input prefilled, Enter or Save to save, Escape to cancel, and no
 * attachments; the draft written before comes back afterwards.
 */
export default function ChatComposer(props: {
  chat: ChatRef;
  session: ChatSession;
  title: string;
  detail: ChatDetail | null;
  /** Hands the parent the function that stages dropped files; returns its unbind. */
  bindDrop?: (stage: (files: File[]) => void) => () => void;
}) {
  /** Each pane has its own composer; emoji insertion finds this one's textarea by id. */
  const textareaId = createUniqueId();
  const [text, setText] = createSignal('');
  const [staged, setStaged] = createSignal<ModalAttachment[]>([]);
  const [sending, setSending] = createSignal(false);
  const [emojiOpen, setEmojiOpen] = createSignal(false);
  /** Panes can be narrow on a wide screen: the composer goes compact by its own width. */
  const [narrow, setNarrow] = createSignal(false);
  const sizeObserver = new ResizeObserver(([entry]) => setNarrow(entry.contentRect.width < 560));
  let mediaInput: HTMLInputElement | undefined;
  let docInput: HTMLInputElement | undefined;
  let textarea: HTMLTextAreaElement | undefined;
  let emojiWrap: HTMLDivElement | undefined;

  const revoke = (list: ModalAttachment[]) => {
    for (const a of list) releaseAttachment(a);
  };

  onSettled(() => {
    const onOutside = (e: MouseEvent) => {
      if (emojiWrap && !emojiWrap.contains(e.target as Node)) setEmojiOpen(false);
    };
    document.addEventListener('mousedown', onOutside);
    return () => {
      document.removeEventListener('mousedown', onOutside);
      sizeObserver.disconnect();
      unbindDrop?.();
      revoke(staged());
    };
  });

  /** Grows with the text up to about six lines. */
  const fitHeight = () => {
    if (!textarea) return;
    textarea.style.height = 'auto';
    textarea.style.height = `${Math.min(textarea.scrollHeight, 132)}px`;
  };

  const editing = () => props.session.editing();
  /** The draft put aside while an own message is edited; it comes back afterwards. */
  let draft: string | null = null;
  createEffect(editing, (m) => {
    if (m) {
      if (draft === null) draft = text();
      setText(m.body ?? '');
      requestAnimationFrame(() => {
        if (!textarea) return;
        fitHeight();
        textarea.focus();
        textarea.setSelectionRange(textarea.value.length, textarea.value.length);
      });
    } else if (draft !== null) {
      setText(draft);
      draft = null;
      requestAnimationFrame(fitHeight);
    }
  });
  const edited = () => text().trim();
  const canSave = () => {
    const m = editing();
    return !!m && edited().length > 0 && edited() !== (m.body ?? '').trim();
  };
  const saveEdit = () => {
    const m = editing();
    if (m && canSave()) props.session.editMessage(m, edited());
  };
  const cancelEdit = () => {
    props.session.cancelEdit();
    textarea?.focus();
  };

  /** Stages files in pick order; `auto` sends photos and videos as media, the rest as documents. */
  const stage = async (files: Iterable<File>, mode: 'media' | 'document' | 'auto' = 'auto') => {
    if (editing()) {
      showToast('Save or cancel the edit before attaching files', 'info');
      return;
    }
    const added = await readAttachmentFiles(files, mode);
    if (added.length > 0) setStaged((prev) => [...prev, ...added]);
  };
  const unbindDrop = props.bindDrop?.((files) => stage(files));

  const addFiles = async (input: HTMLInputElement, mode: 'media' | 'document') => {
    const files = Array.from(input.files ?? []);
    input.value = '';
    await stage(files, mode);
  };

  /** Pasted files (screenshots, copied images); a paste with text stays a text paste. */
  const onPaste = (e: ClipboardEvent) => {
    const data = e.clipboardData;
    if (!data || data.files.length === 0 || data.types.includes('text/plain')) return;
    e.preventDefault();
    stage(Array.from(data.files));
  };

  const remove = (att: ModalAttachment) => {
    revoke([att]);
    setStaged((prev) => prev.filter((a) => a !== att));
  };

  const replace = (att: ModalAttachment, next: ModalAttachment) => {
    // Edits and trims make new URLs; free only the ones the replacement no longer uses.
    if (att.blobUrl !== next.blobUrl && att.blobUrl?.startsWith('blob:'))
      URL.revokeObjectURL(att.blobUrl);
    if (att.previewUrl && att.previewUrl !== next.previewUrl) URL.revokeObjectURL(att.previewUrl);
    setStaged((prev) => prev.map((a) => (a === att ? next : a)));
  };

  const sourceUrl = (att: ModalAttachment) =>
    att.blobUrl || `data:${att.mimeType};base64,${att.fileDataB64}`;

  const editPhoto = (att: ModalAttachment) =>
    setActiveModal({
      type: 'edit_photo',
      fileName: att.fileName,
      imageUrl: sourceUrl(att),
      onSave: async (editedDataUrl, thumbnailB64) =>
        replace(att, await withEditedPhoto(att, editedDataUrl, thumbnailB64))
    });

  const trimVideo = (att: ModalAttachment) =>
    setActiveModal({
      type: 'cut_video',
      fileName: att.fileName,
      videoUrl: sourceUrl(att),
      fileSize: att.fileSize,
      onTrim: async (selection) => {
        try {
          replace(att, await trimStagedVideo(att, selection));
          showToast('Video trimmed', 'success');
        } catch (e) {
          showToast(
            `Could not trim the video: ${e instanceof Error ? e.message : String(e)}`,
            'error'
          );
        }
      }
    });

  const clearStaged = () => {
    revoke(staged());
    setStaged([]);
  };

  const canSend = () => !sending() && (text().trim().length > 0 || staged().length > 0);

  const send = async () => {
    if (!canSend()) return;
    const atts = staged();
    setSending(true);
    const ok = await sendChatMessage(props.chat, text().trim(), toSendAttachments(atts));
    setSending(false);
    if (!ok) return;
    setText('');
    revoke(atts);
    setStaged([]);
    requestAnimationFrame(fitHeight);
  };

  const placeholder = () =>
    editing()
      ? 'Edit message…'
      : staged().length > 0
        ? 'Optional caption…'
        : narrow()
          ? 'Message…'
          : `Write a message to ${props.title} as ${props.chat.accountId}…`;

  return (
    <Show
      when={!props.detail?.send_block_reason}
      fallback={
        <div class="border-t border-border bg-sidebar px-4 py-2.5 max-[900px]:px-3">
          <p
            role="status"
            class="flex items-center justify-center gap-2 min-h-10 px-4 py-2.5 rounded-lg bg-[#202c33]/60 border border-border text-xs text-text-muted text-center"
          >
            <Lock size={13} class="shrink-0" />
            {sendBlockMessage(props.detail!.send_block_reason!, props.chat.accountId)}
          </p>
        </div>
      }
    >
      <div
        ref={(el) => sizeObserver.observe(el)}
        class="@container border-t border-border bg-sidebar px-4 py-2.5 max-[900px]:px-3 flex flex-col gap-2.5"
      >
        <input
          ref={mediaInput}
          type="file"
          accept="image/*,video/*"
          multiple
          class="hidden"
          onChange={(e) => addFiles(e.currentTarget, 'media')}
        />
        <input
          ref={docInput}
          type="file"
          accept="*/*"
          multiple
          class="hidden"
          onChange={(e) => addFiles(e.currentTarget, 'document')}
        />

        <Show when={editing()}>
          {(m) => (
            <div class="flex items-start gap-2.5 rounded-lg border border-border bg-card pl-2 pr-1 py-1.5">
              <span
                aria-hidden="true"
                class="w-[3px] self-stretch min-h-7 rounded-[2px] bg-accent shrink-0"
              />
              <Pencil size={13} class="shrink-0 mt-0.5 text-accent-hover" />
              <div class="flex-1 min-w-0">
                <p class="text-[11px] leading-4 font-bold text-accent-hover">Edit message</p>
                <p class="text-xs leading-4 text-text-muted line-clamp-2 break-words whitespace-pre-wrap">
                  {m().body}
                </p>
              </div>
              <button
                type="button"
                class={STAGED_BTN}
                aria-label="Cancel editing"
                title="Cancel editing (Esc)"
                onClick={cancelEdit}
              >
                <X size={13} />
              </button>
            </div>
          )}
        </Show>

        <Show when={staged().length > 0 && !editing()}>
          <div class="rounded-xl border border-border bg-card p-2.5 flex flex-col gap-2 max-[900px]:border-x-0 max-[900px]:rounded-none max-[900px]:-mx-3 max-[900px]:-mt-2.5 max-[900px]:bg-transparent max-[900px]:border-t-0">
            <div class="flex items-center justify-between gap-2">
              <span class="text-[11px] font-bold text-text-muted">
                {staged().length} staged attachment{staged().length === 1 ? '' : 's'}
              </span>
              <button
                type="button"
                class="h-6 px-2.5! rounded-md! text-[11px]! font-semibold! border! border-danger! bg-danger-dim! text-danger! hover:bg-danger! hover:text-white! cursor-pointer outline-none focus-visible:ring-2 focus-visible:ring-danger/60"
                onClick={clearStaged}
              >
                Clear all
              </button>
            </div>
            <ul class="flex gap-2 overflow-x-auto pb-0.5" aria-label="Staged attachments">
              <For each={staged()}>
                {(att) => {
                  // Photos show their scaled preview; `thumbnailB64` is a video frame (or Photo
                  // Studio's square thumbnail, which distorts non-square photos).
                  const thumb = att.mimeType.startsWith('image/')
                    ? att.sendAs === 'media'
                      ? att.previewUrl
                      : undefined
                    : att.thumbnailB64
                      ? `data:image/jpeg;base64,${att.thumbnailB64}`
                      : undefined;
                  return (
                    <li class="shrink-0 w-[232px] max-sm:w-[196px] flex items-center gap-2 p-1.5 pr-1 rounded-lg border border-border-light bg-sidebar min-w-0">
                      <div class="relative w-9 h-9 shrink-0 rounded-md overflow-hidden bg-[#202c33] flex items-center justify-center">
                        <Show when={thumb} fallback={<FileText size={16} class="text-info" />}>
                          <img
                            src={thumb}
                            alt=""
                            decoding="async"
                            class="w-full h-full object-cover"
                          />
                          <Show when={att.mimeType.startsWith('video/')}>
                            <span class="absolute inset-0 bg-black/40 flex items-center justify-center">
                              <Play size={10} fill="currentColor" class="text-white ml-0.5" />
                            </span>
                          </Show>
                        </Show>
                      </div>
                      <div class="flex-1 min-w-0">
                        <p
                          class="text-xs font-semibold text-text-main truncate"
                          title={att.fileName}
                        >
                          {att.fileName}
                        </p>
                        <p class="max-sm:hidden tabular-nums text-[11px] text-text-muted truncate">
                          {attachmentKind(att)} · {formatBytes(att.fileSize)}
                        </p>
                      </div>
                      <Show when={att.sendAs === 'media' && att.mimeType.startsWith('image/')}>
                        <button
                          type="button"
                          class={STAGED_BTN}
                          aria-label={`Edit ${att.fileName}`}
                          title="Edit photo: crop, draw, filters, text"
                          onClick={() => editPhoto(att)}
                        >
                          <Crop size={13} />
                        </button>
                      </Show>
                      <Show when={att.sendAs === 'media' && att.mimeType.startsWith('video/')}>
                        <button
                          type="button"
                          class={STAGED_BTN}
                          aria-label={`Trim ${att.fileName}`}
                          title="Trim video"
                          onClick={() => trimVideo(att)}
                        >
                          <Scissors size={13} />
                        </button>
                      </Show>
                      <button
                        type="button"
                        class={STAGED_BTN}
                        aria-label={`Remove ${att.fileName}`}
                        title={`Remove ${att.fileName}`}
                        onClick={() => remove(att)}
                      >
                        <X size={13} />
                      </button>
                    </li>
                  );
                }}
              </For>
            </ul>
          </div>
        </Show>

        <div class="flex items-end gap-2.5 @max-[480px]:gap-2">
          <div class="relative max-sm:hidden" ref={emojiWrap}>
            <TipButton
              class={`${TOOL_BTN} ${emojiOpen() ? 'border-accent! text-accent!' : ''}`}
              aria-label="Insert emoji"
              aria-expanded={emojiOpen() ? 'true' : 'false'}
              tip="Emoji"
              onClick={() => setEmojiOpen(!emojiOpen())}
            >
              <Smile size={16} />
            </TipButton>
            <Show when={emojiOpen()}>
              <div class="absolute left-0 bottom-full mb-2 bg-card border border-border-light rounded-xl shadow-popover p-2.5 z-40 w-64 animate-popover">
                <div class="grid grid-cols-6 gap-1">
                  <For each={EMOJIS}>
                    {(em) => (
                      <button
                        type="button"
                        class="w-8 h-8 p-0! flex items-center justify-center text-base! rounded-lg! border-none! bg-transparent! hover:bg-[#202c33]! cursor-pointer outline-none focus-visible:ring-2 focus-visible:ring-accent/70"
                        onClick={() => {
                          insertToken(textareaId, text, setText, em);
                          setEmojiOpen(false);
                        }}
                      >
                        {em}
                      </button>
                    )}
                  </For>
                </div>
              </div>
            </Show>
          </div>
          <TipButton
            class={TOOL_BTN}
            aria-label="Attach photos or videos"
            aria-disabled={editing() ? 'true' : undefined}
            tip={editing() ? "Attachments can't be added while editing" : 'Photos and videos'}
            onClick={() => !editing() && mediaInput?.click()}
          >
            <ImageIcon size={16} />
          </TipButton>
          <TipButton
            class={TOOL_BTN}
            aria-label="Attach documents"
            aria-disabled={editing() ? 'true' : undefined}
            tip={editing() ? "Attachments can't be added while editing" : 'Documents'}
            onClick={() => !editing() && docInput?.click()}
          >
            <Paperclip size={16} />
          </TipButton>
          <textarea
            ref={textarea}
            id={textareaId}
            rows={1}
            aria-label={editing() ? `Edit message to ${props.title}` : `Message to ${props.title}`}
            placeholder={placeholder()}
            class={`flex-1 min-w-0 h-10 min-h-10 max-h-[132px] resize-none rounded-[10px] bg-[#202c33] border px-3.5 py-[10px] text-[13px] leading-[18px] text-text-main placeholder-text-muted outline-none transition-colors focus:border-accent ${
              staged().length > 0 || editing() ? 'border-accent' : 'border-border-light'
            }`}
            value={text()}
            onInput={(e) => {
              setText(e.currentTarget.value);
              fitHeight();
            }}
            onPaste={onPaste}
            onKeyDown={(e) => {
              if (e.key === 'Escape' && editing()) {
                e.preventDefault();
                e.stopPropagation();
                cancelEdit();
              } else if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
                e.preventDefault();
                if (editing()) saveEdit();
                else send();
              }
            }}
          />
          <Show
            when={editing()}
            fallback={
              <button
                type="button"
                class={SEND_BTN}
                disabled={!canSend()}
                aria-label={sending() ? 'Sending' : `Send to ${props.title}`}
                onClick={send}
              >
                <Show when={sending()} fallback={<Send size={15} />}>
                  <RefreshCw size={15} class="animate-spin" />
                </Show>
                <span class="@max-[480px]:hidden">{sending() ? 'Sending…' : 'Send'}</span>
              </button>
            }
          >
            <button
              type="button"
              class={SEND_BTN}
              disabled={!canSave()}
              aria-label="Save edit"
              onClick={saveEdit}
            >
              <Check size={15} />
              <span class="@max-[480px]:hidden">Save</span>
            </button>
          </Show>
        </div>
      </div>
    </Show>
  );
}
