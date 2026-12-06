import { createSignal, onSettled, Show, For } from 'solid-js';
import {
  accounts,
  showToast,
  fetchCampaigns,
  switchView,
  setActiveModal,
  senderProfileName
} from '../store';
import { getAccountStatusState } from '../types';
import {
  EMOJIS,
  formatWhatsAppText,
  campName,
  setCampName,
  campAccounts,
  setCampAccounts,
  campTemplate,
  setCampTemplate,
  campMinDelay,
  setCampMinDelay,
  campMaxDelay,
  setCampMaxDelay,
  campAttachmentsList,
  setCampAttachmentsList,
  campTab,
  setCampTab,
  wrapText,
  insertToken,
  processAttachmentFile,
  trimStagedVideo,
  withEditedPhoto,
  composerBtn,
  COMPOSER_BADGE
} from './shared';
import {
  Users,
  ChevronDown,
  Check,
  CheckCheck,
  Bold,
  Paperclip,
  Smile,
  Image as ImageIcon,
  Video,
  Scissors,
  X,
  Type,
  Eye,
  Camera,
  Trash2,
  FileText,
  Play,
  Crop,
  Plus
} from '../../icons';
import { MaskedPhone } from '../MaskedPhone';
import Segmented from '../Segmented';
import DelayRangeFields, { delayRangeError, messagesPerHour } from '../DelayRangeFields';
import SenderNameHint from '../SenderNameHint';

const LABEL_CLASS = 'block text-xs font-semibold text-text-muted';

export default function CreateCampaignModal(props: {
  preserveState?: boolean;
  onClose: () => void;
}) {
  const [campEmojiOpen, setCampEmojiOpen] = createSignal(false);
  const [campFormatOpen, setCampFormatOpen] = createSignal(false);
  const [campAccountDropdownOpen, setCampAccountDropdownOpen] = createSignal(false);
  let campAccountDropdownRef: HTMLDivElement | undefined;
  let campEmojiWrapRef: HTMLDivElement | undefined;
  let campFormatWrapRef: HTMLDivElement | undefined;
  let campFileInputMediaRef: HTMLInputElement | undefined;
  let campFileInputDocRef: HTMLInputElement | undefined;

  const minDelay = () => parseInt(campMinDelay(), 10);
  const maxDelay = () => parseInt(campMaxDelay(), 10);
  /** Why Create is disabled, or '' when the campaign can be created. */
  const blocker = () => {
    if (!campName().trim()) return 'Name the campaign to create it';
    if (campAccounts().length === 0) return 'Pick at least one sender';
    if (!campTemplate().trim() && campAttachmentsList().length === 0)
      return 'Write a message or attach a file';
    return delayRangeError(minDelay(), maxDelay());
  };
  /** Senders work in parallel, each pacing itself with the delay range. */
  const hourlyRate = () =>
    delayRangeError(minDelay(), maxDelay())
      ? null
      : messagesPerHour(minDelay(), maxDelay()) * Math.max(1, campAccounts().length);
  const campMediaCount = () =>
    campAttachmentsList().filter(
      (a) =>
        a.sendAs === 'media' || a.mimeType.startsWith('image/') || a.mimeType.startsWith('video/')
    ).length;
  const campDocCount = () =>
    campAttachmentsList().filter(
      (a) =>
        a.sendAs === 'document' &&
        !a.mimeType.startsWith('image/') &&
        !a.mimeType.startsWith('video/')
    ).length;
  /** Profile name of the first picked sender that has one, shown in the preview. */
  const sampleSenderName = () => campAccounts().map(senderProfileName).find(Boolean) || 'Sender';

  onSettled(() => {
    if (!props.preserveState) {
      setCampName('');
      setCampAccounts(accounts().map((a) => a.account_id));
      setCampTemplate('Hello {name}, this is an automated announcement.');
      setCampMinDelay('20');
      setCampMaxDelay('45');
      setCampAttachmentsList([]);
      setCampTab('editor');
    }
    const handleOutsideClick = (e: MouseEvent) => {
      const target = e.target as Node;
      if (campAccountDropdownRef && !campAccountDropdownRef.contains(target))
        setCampAccountDropdownOpen(false);
      if (campEmojiWrapRef && !campEmojiWrapRef.contains(target)) setCampEmojiOpen(false);
      if (campFormatWrapRef && !campFormatWrapRef.contains(target)) setCampFormatOpen(false);
    };
    document.addEventListener('mousedown', handleOutsideClick);
    return () => {
      document.removeEventListener('mousedown', handleOutsideClick);
    };
  });

  return (
    <div class="space-y-4">
      {/* 1. Campaign Name */}
      <div>
        <label for="camp-name" class={[LABEL_CLASS, 'mb-1.5']}>
          Campaign name
        </label>
        <input
          id="camp-name"
          type="text"
          class="w-full bg-panel border border-border-light rounded-xl px-3.5 py-2.5 text-sm text-text-main focus:outline-none focus:border-accent transition-colors"
          placeholder="e.g. October product launch"
          value={campName()}
          onInput={(e) => setCampName(e.currentTarget.value)}
        />
      </div>

      {/* 2. Multi-Sender WhatsApp Account Selection Dropdown */}
      <div class="relative" ref={campAccountDropdownRef}>
        <div class="flex items-center justify-between mb-1.5">
          <span class={LABEL_CLASS}>Senders</span>
          <span class="text-[11px] text-text-muted">
            {campAccounts().length === accounts().length
              ? 'All accounts'
              : `${campAccounts().length} of ${accounts().length} accounts`}
          </span>
        </div>

        {/* Dropdown Trigger Button */}
        <button
          type="button"
          style={{
            border: '1px solid var(--color-border-light)',
            background: 'var(--color-panel)'
          }}
          class={[
            'w-full min-h-[42px] px-3.5 py-2 leading-(--text-xs--line-height) justify-between focus:outline-none',
            {
              'shadow-[0_0_0_2px_color-mix(in_oklab,var(--color-accent)_15%,transparent)]':
                campAccountDropdownOpen()
            }
          ]}
          onClick={() => setCampAccountDropdownOpen(!campAccountDropdownOpen())}
        >
          <div class="flex items-center gap-1.5 flex-wrap min-w-0 flex-1 py-0.5">
            <Show
              when={campAccounts().length > 0}
              fallback={<span class="text-text-muted">Select sender accounts…</span>}
            >
              <Show
                when={campAccounts().length === accounts().length && accounts().length > 1}
                fallback={
                  <For each={campAccounts()}>
                    {(accId) => (
                      <span class="inline-flex items-center gap-1 px-2 py-0.5 rounded-md bg-surface border border-border-light text-[11px] text-text-main font-medium shrink-0">
                        <span class="w-4 h-4 rounded-full bg-accent/20 text-accent font-bold text-[11px] leading-none flex items-center justify-center">
                          {accId.charAt(0).toUpperCase()}
                        </span>
                        <span>{accId}</span>
                      </span>
                    )}
                  </For>
                }
              >
                <span class="inline-flex items-center gap-1.5 text-xs text-text-main font-semibold">
                  <span class="w-5 h-5 rounded-full bg-accent/20 text-accent flex items-center justify-center">
                    <Users size={12} />
                  </span>
                  <span>All connected accounts ({accounts().length})</span>
                </span>
              </Show>
            </Show>
          </div>

          <div class="flex items-center gap-2 shrink-0 ml-2">
            <ChevronDown
              size={14}
              class={[
                'text-text-muted transition-transform duration-200',
                { 'rotate-180 text-accent': campAccountDropdownOpen() }
              ]}
            />
          </div>
        </button>

        {/* Popover Menu */}
        <Show when={campAccountDropdownOpen()}>
          <div class="absolute left-0 right-0 top-full mt-1.5 bg-card border border-border-light rounded-xl shadow-dropdown p-2 z-[100] animate-popover space-y-2">
            {/* Header Actions: Select All, Active Only */}
            <div class="flex items-center justify-between pb-2 border-b border-border px-1">
              <span class="text-[11px] font-bold text-text-muted tabular-nums">
                Select senders ({campAccounts().length}/{accounts().length})
              </span>
              <div class="flex items-center gap-1.5">
                <button
                  type="button"
                  class="px-2 py-0.5"
                  onClick={() => setCampAccounts(accounts().map((a) => a.account_id))}
                >
                  <Check size={10} stroke-width={2.5} />
                  <span>Select all</span>
                </button>
                <button
                  type="button"
                  class="px-2 py-0.5"
                  onClick={() => {
                    const active =
                      accounts().find((a) => a.is_active)?.account_id || accounts()[0]?.account_id;
                    setCampAccounts(active ? [active] : []);
                  }}
                >
                  Active only
                </button>
              </div>
            </div>

            {/* Accounts List in Dropdown */}
            <div class="space-y-1 max-h-48 overflow-y-auto pr-0.5">
              <For each={accounts()}>
                {(acc) => {
                  const isSelected = () => campAccounts().includes(acc.account_id);
                  const status = () => getAccountStatusState(acc.status);
                  const isOnline = () => status() === 'Connected';
                  return (
                    <div
                      class={[
                        'p-2 px-2.5 rounded-lg flex items-center justify-between cursor-pointer text-xs transition-all border',
                        isSelected()
                          ? 'bg-accent/10 border-accent/60 text-text-main'
                          : 'bg-transparent border-transparent text-text-muted hover:bg-surface hover:text-text-main'
                      ]}
                      onClick={() => {
                        const current = campAccounts();
                        if (current.includes(acc.account_id)) {
                          if (current.length > 1) {
                            setCampAccounts(current.filter((id) => id !== acc.account_id));
                          } else {
                            showToast('Select at least one sender account', 'info');
                          }
                        } else {
                          setCampAccounts([...current, acc.account_id]);
                        }
                      }}
                    >
                      <div class="flex items-center gap-2.5 min-w-0">
                        <div
                          class={[
                            'w-6 h-6 rounded-full border flex items-center justify-center text-[11px] font-bold shrink-0 transition-colors',
                            isSelected()
                              ? 'bg-accent border-accent text-white'
                              : 'bg-surface border-border-light text-text-muted'
                          ]}
                        >
                          {acc.account_id.charAt(0).toUpperCase()}
                        </div>
                        <div class="min-w-0">
                          <span
                            class={[
                              'font-semibold text-xs block truncate leading-tight',
                              isSelected() ? 'text-text-main' : 'text-text-muted'
                            ]}
                          >
                            {acc.account_id}
                          </span>
                          <span class="text-[11px] tabular-nums block mt-0.5 text-text-muted truncate">
                            {acc.phone_number ? (
                              <MaskedPhone value={`+${acc.phone_number}`} />
                            ) : (
                              status()
                            )}
                          </span>
                        </div>
                      </div>

                      <div class="flex items-center gap-2 shrink-0">
                        <span
                          class={['w-2 h-2 rounded-full', isOnline() ? 'bg-accent' : 'bg-danger']}
                          title={isOnline() ? 'Connected' : 'Disconnected'}
                        />
                        <div
                          class={[
                            'w-4 h-4 rounded-md border flex items-center justify-center transition-all',
                            isSelected()
                              ? 'bg-accent border-accent text-white shadow-xs'
                              : 'border-border-light bg-panel'
                          ]}
                        >
                          <Show when={isSelected()}>
                            <Check size={11} stroke-width={3} />
                          </Show>
                        </div>
                      </div>
                    </div>
                  );
                }}
              </For>
            </div>
          </div>
        </Show>

        {/* One line on what the pool means for speed, instead of a callout card. */}
        <p class="mt-1.5 text-[11px] text-text-muted flex items-center gap-1.5 m-0">
          <Users size={11} class="text-accent shrink-0" />
          <span>
            {campAccounts().length > 1
              ? `${campAccounts().length} senders work in parallel`
              : 'One sender'}
            <Show when={hourlyRate()}>
              {(rate) => <>, at most about {rate().toLocaleString()} messages an hour</>}
            </Show>
            <Show when={campAccounts().length <= 1 && accounts().length > 1}>
              . Add senders to go faster.
            </Show>
          </span>
        </p>
      </div>

      {/* 3. Template Body with Quick Tags, Emoticons & Formatting */}
      <div>
        <div class="flex items-center justify-between mb-2">
          <span class={LABEL_CLASS}>Message</span>
          <Segmented
            mode="tabs"
            fill
            label="Template view"
            class="w-52"
            options={[
              { value: 'editor' as const, icon: Type, label: 'Editor' },
              { value: 'preview' as const, icon: Eye, label: 'Preview' }
            ]}
            value={campTab()}
            onChange={setCampTab}
          />
        </div>

        {/* Hidden Inputs for Campaign Files */}
        <input
          type="file"
          accept="image/*,video/*"
          multiple
          class="hidden"
          ref={campFileInputMediaRef}
          onChange={async (e) => {
            const files = Array.from(e.currentTarget.files || []);
            for (const file of files) {
              const att = await processAttachmentFile(file, 'media');
              if (att) {
                setCampAttachmentsList((prev) => [...prev, att]);
              }
            }
            e.currentTarget.value = '';
          }}
        />
        <input
          type="file"
          accept="*/*"
          multiple
          class="hidden"
          ref={campFileInputDocRef}
          onChange={async (e) => {
            const files = Array.from(e.currentTarget.files || []);
            for (const file of files) {
              const att = await processAttachmentFile(file, 'document');
              if (att) {
                setCampAttachmentsList((prev) => [...prev, att]);
              }
            }
            e.currentTarget.value = '';
          }}
        />

        {/* 1. EDITOR TAB VIEW */}
        <Show when={campTab() === 'editor'}>
          {/* Attached Files List if any */}
          <Show when={campAttachmentsList().length > 0}>
            <div class="mb-3 p-3 bg-surface-sunken border border-border-light rounded-xl space-y-2.5 animate-fade">
              <div class="flex items-center justify-between text-xs pb-2 border-b border-border flex-wrap gap-2">
                <span class="font-bold text-text-main flex items-center gap-2 text-xs">
                  <Paperclip size={14} class="text-accent" />
                  <span>Attached files</span>
                  <span class="px-2 py-0.5 rounded-full text-[11px] font-bold tabular-nums bg-accent/20 text-accent border border-accent/35">
                    {campAttachmentsList().length}
                  </span>
                </span>
                <div class="flex items-center gap-1.5">
                  <button
                    type="button"
                    class="px-2.5 py-1 leading-(--text-xs--line-height) shadow-xs active:scale-95"
                    onClick={() => campFileInputMediaRef?.click()}
                    title="Attach photos and videos to send as inline media"
                  >
                    <Camera size={12} class="text-accent" />
                    <span>+ Media</span>
                  </button>
                  <button
                    type="button"
                    class="px-2.5 py-1 leading-(--text-xs--line-height) shadow-xs active:scale-95"
                    onClick={() => campFileInputDocRef?.click()}
                    title="Attach any document file (PDF, docx, etc.)"
                  >
                    <Paperclip size={12} class="text-info" />
                    <span>+ Attachment</span>
                  </button>
                  <button
                    type="button"
                    class="px-2.5 py-1 leading-(--text-xs--line-height) active:scale-95"
                    onClick={() => setCampAttachmentsList([])}
                    title="Remove all attached files"
                  >
                    <Trash2 size={12} />
                    <span>Clear all</span>
                  </button>
                </div>
              </div>

              <div class="space-y-2 max-h-52 overflow-y-auto p-0.5 pr-1">
                <For each={campAttachmentsList()}>
                  {(att, idx) => {
                    const isImg = () => att.mimeType.startsWith('image/');
                    const isVid = () => att.mimeType.startsWith('video/');
                    const isDocMode = () => att.sendAs === 'document';
                    return (
                      <div class="p-2.5 px-3 bg-panel hover:bg-panel-hover border border-border-light hover:border-accent/40 rounded-xl flex items-center justify-between gap-3 text-xs transition-all shadow-xs group">
                        <div class="flex items-center gap-3 min-w-0 flex-1">
                          {/* Media Thumbnail */}
                          <div class="w-11 h-11 rounded-lg bg-surface border border-border-light overflow-hidden flex items-center justify-center shrink-0 shadow-xs">
                            <Show
                              when={att.thumbnailB64}
                              fallback={
                                <Show
                                  when={isVid()}
                                  fallback={
                                    <Show
                                      when={isImg()}
                                      fallback={<FileText size={18} class="text-info" />}
                                    >
                                      <ImageIcon size={18} class="text-accent" />
                                    </Show>
                                  }
                                >
                                  <Video size={18} class="text-info" />
                                </Show>
                              }
                            >
                              <div class="relative w-full h-full flex items-center justify-center">
                                <img
                                  src={`data:image/jpeg;base64,${att.thumbnailB64}`}
                                  alt=""
                                  class="w-full h-full object-cover"
                                />
                                <Show when={isVid()}>
                                  <div class="absolute inset-0 bg-black/40 flex items-center justify-center">
                                    <Play size={11} fill="currentColor" class="text-white ml-0.5" />
                                  </div>
                                </Show>
                              </div>
                            </Show>
                          </div>

                          {/* File Name & Delivery Details */}
                          <div class="min-w-0 flex-1">
                            <strong
                              class="text-xs font-semibold text-text-main block truncate max-w-[200px] sm:max-w-[300px] tracking-tight leading-snug"
                              title={att.fileName}
                            >
                              {att.fileName}
                            </strong>
                            <div class="flex items-center gap-2 mt-1 flex-wrap">
                              <span class="text-[11px] text-text-muted tabular-nums">
                                {(att.fileSize / 1024).toFixed(1)} KB
                              </span>
                              <span class="text-border-light">&bull;</span>
                              {/* Delivery Mode Toggle Pill */}
                              <button
                                type="button"
                                class={[
                                  'px-2 py-0.5 rounded-full text-[11px] font-semibold flex items-center gap-1 transition-colors cursor-pointer border',
                                  isDocMode()
                                    ? 'bg-info/15 text-info border-info/40 hover:bg-info/30'
                                    : 'bg-accent/15 text-accent border-accent/40 hover:bg-accent/30'
                                ]}
                                title={
                                  isDocMode()
                                    ? 'Sent as a document in original quality, up to 100 MB. Switch to media.'
                                    : 'Sent as media with a WhatsApp preview, up to 16 MB. Switch to document.'
                                }
                                onClick={() => {
                                  setCampAttachmentsList((prev) =>
                                    prev.map((item, i) =>
                                      i === idx()
                                        ? {
                                            ...item,
                                            sendAs: item.sendAs === 'media' ? 'document' : 'media'
                                          }
                                        : item
                                    )
                                  );
                                }}
                              >
                                <Show when={isDocMode()} fallback={<Video size={10} />}>
                                  <FileText size={10} />
                                </Show>
                                <span>{isDocMode() ? 'Document' : 'Media'}</span>
                              </button>
                            </div>
                          </div>
                        </div>

                        {/* Actions: Edit Photo, Cut/Trim, Remove */}
                        <div class="flex items-center gap-2 shrink-0">
                          <Show when={isImg()}>
                            <button
                              type="button"
                              class="h-7 px-2.5 leading-(--text-xs--line-height) shadow-xs active:scale-95"
                              title="Edit photo"
                              onClick={() => {
                                setActiveModal({
                                  type: 'edit_photo',
                                  fileName: att.fileName,
                                  imageUrl:
                                    att.blobUrl || `data:${att.mimeType};base64,${att.fileDataB64}`,
                                  returnToCreateCampaign: true,
                                  onSave: async (editedDataUrl, thumbnailB64) => {
                                    const edited = await withEditedPhoto(
                                      att,
                                      editedDataUrl,
                                      thumbnailB64
                                    );
                                    const at = idx();
                                    setCampAttachmentsList((prev) =>
                                      prev.map((item, i) => (i === at ? edited : item))
                                    );
                                    showToast('Photo updated', 'success');
                                    setActiveModal({
                                      type: 'create_campaign',
                                      preserveState: true
                                    });
                                  }
                                });
                              }}
                            >
                              <Crop size={12} />
                              <span>Edit photo</span>
                            </button>
                          </Show>
                          <Show when={isVid()}>
                            <button
                              type="button"
                              class="h-7 px-2.5 leading-(--text-xs--line-height) shadow-xs active:scale-95"
                              title="Trim video"
                              onClick={() => {
                                setActiveModal({
                                  type: 'cut_video',
                                  fileName: att.fileName,
                                  videoUrl:
                                    att.blobUrl ||
                                    (att.fileDataB64
                                      ? `data:${att.mimeType};base64,${att.fileDataB64}`
                                      : ''),
                                  fileSize: att.fileSize,
                                  returnToCreateCampaign: true,
                                  onTrim: async (selection) => {
                                    try {
                                      const trimmed = await trimStagedVideo(att, selection);
                                      const at = idx();
                                      setCampAttachmentsList((prev) =>
                                        prev.map((item, i) => (i === at ? trimmed : item))
                                      );
                                      showToast('Video trimmed', 'success');
                                      setActiveModal({
                                        type: 'create_campaign',
                                        preserveState: true
                                      });
                                    } catch (e) {
                                      showToast(
                                        `Could not trim the video: ${e instanceof Error ? e.message : String(e)}`,
                                        'error'
                                      );
                                    }
                                  }
                                });
                              }}
                            >
                              <Scissors size={12} />
                              <span>Trim</span>
                            </button>
                          </Show>
                          <button
                            type="button"
                            class="w-7 h-7 justify-center p-0"
                            title={`Remove ${att.fileName}`}
                            onClick={() => {
                              setCampAttachmentsList((prev) => prev.filter((_, i) => i !== idx()));
                            }}
                          >
                            <X size={13} />
                          </button>
                        </div>
                      </div>
                    );
                  }}
                </For>
              </div>
            </div>
          </Show>

          <div class="relative w-full">
            <textarea
              id="createCampTemplateTextarea"
              class="w-full bg-panel border border-border-light focus:border-accent rounded-xl p-3.5 pb-11 text-sm text-text-main h-[220px] min-h-[220px] resize-y font-sans leading-relaxed transition-colors"
              value={campTemplate()}
              onInput={(e) => setCampTemplate(e.currentTarget.value)}
              placeholder="Hello {name}, this is an automated announcement."
            />

            {/* Floating Bottom-Left Dynamic Personalization Tags */}
            <div class="absolute left-2.5 bottom-2.5 flex items-center gap-1.5 z-20">
              <button
                type="button"
                style={{
                  border: '1px solid var(--color-border-light)',
                  background: 'var(--color-card)'
                }}
                class="h-7 px-2.5 leading-(--text-xs--line-height) font-mono active:scale-95 shadow-xs"
                onClick={() =>
                  insertToken(
                    'createCampTemplateTextarea',
                    campTemplate,
                    setCampTemplate,
                    ' {name}'
                  )
                }
                title="Insert the recipient's name"
              >
                +{'{name}'}
              </button>
              <button
                type="button"
                style={{
                  border: '1px solid var(--color-border-light)',
                  background: 'var(--color-card)'
                }}
                class="h-7 px-2.5 leading-(--text-xs--line-height) font-mono active:scale-95 shadow-xs"
                onClick={() =>
                  insertToken(
                    'createCampTemplateTextarea',
                    campTemplate,
                    setCampTemplate,
                    ' {phone}'
                  )
                }
                title="Insert the recipient's phone number"
              >
                +{'{phone}'}
              </button>
              <button
                type="button"
                style={{
                  border: '1px solid var(--color-border-light)',
                  background: 'var(--color-card)'
                }}
                // No room beside the composer tools on phones; the Template tab offers it there.
                class="h-7 px-2.5 leading-(--text-xs--line-height) font-mono active:scale-95 shadow-xs max-sm:hidden"
                onClick={() =>
                  insertToken(
                    'createCampTemplateTextarea',
                    campTemplate,
                    setCampTemplate,
                    ' {sender_name}'
                  )
                }
                title="Insert the WhatsApp profile name of the account sending each message"
              >
                +{'{sender_name}'}
              </button>
            </div>

            {/* Floating Bottom-Right Tools (Media, Document, Emoji & Formatting) */}
            <div class="absolute right-2.5 bottom-2.5 flex items-center gap-1.5 z-20">
              {/* 1. Floating Media Picker Button */}
              <button
                type="button"
                class={composerBtn(campMediaCount() > 0)}
                title="Attach photos or videos"
                onClick={() => campFileInputMediaRef?.click()}
              >
                <Camera size={14} />
                <Show when={campMediaCount() > 0}>
                  <span class={COMPOSER_BADGE}>{campMediaCount()}</span>
                </Show>
              </button>

              {/* 2. Floating Document Picker Button */}
              <button
                type="button"
                class={composerBtn(campDocCount() > 0)}
                title="Attach documents"
                onClick={() => campFileInputDocRef?.click()}
              >
                <Paperclip size={14} />
                <Show when={campDocCount() > 0}>
                  <span class={COMPOSER_BADGE}>{campDocCount()}</span>
                </Show>
              </button>

              <div class="w-[1px] h-3.5 bg-surface-hover mx-0.5" />

              {/* 3. Emoji Popover */}
              <div class="relative" ref={campEmojiWrapRef}>
                <button
                  type="button"
                  class={composerBtn(campEmojiOpen())}
                  title="Emoji"
                  aria-expanded={campEmojiOpen() ? 'true' : 'false'}
                  onClick={() => {
                    setCampEmojiOpen(!campEmojiOpen());
                    setCampFormatOpen(false);
                  }}
                >
                  <Smile size={14} />
                </button>

                <Show when={campEmojiOpen()}>
                  <div class="absolute right-0 bottom-full mb-2 bg-card border border-border-light rounded-xl shadow-popover p-2.5 z-40 w-64 animate-popover">
                    <div class="text-[11px] font-bold text-text-muted mb-2 pb-1 border-b border-border">
                      Emoji
                    </div>
                    <div class="grid grid-cols-6 gap-1 max-h-40 overflow-y-auto p-0.5">
                      <For each={EMOJIS}>
                        {(em) => (
                          <button
                            type="button"
                            style={{ border: 'none', background: 'transparent' }}
                            class="w-7 h-7 justify-center leading-(--text-base--line-height) p-0"
                            onClick={() => {
                              insertToken(
                                'createCampTemplateTextarea',
                                campTemplate,
                                setCampTemplate,
                                em
                              );
                              setCampEmojiOpen(false);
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

              {/* 4. Formatting Shortcuts Popover */}
              <div class="relative" ref={campFormatWrapRef}>
                <button
                  type="button"
                  class={composerBtn(campFormatOpen())}
                  title="Formatting"
                  aria-expanded={campFormatOpen() ? 'true' : 'false'}
                  onClick={() => {
                    setCampFormatOpen(!campFormatOpen());
                    setCampEmojiOpen(false);
                  }}
                >
                  <Bold size={14} />
                </button>

                <Show when={campFormatOpen()}>
                  <div class="absolute right-0 bottom-full mb-2 bg-card border border-border-light rounded-xl shadow-popover p-2 z-40 w-64 animate-popover space-y-1">
                    <div class="text-[11px] font-bold text-text-muted mb-1.5 px-1 pb-1 border-b border-border">
                      Formatting
                    </div>
                    <div
                      class="flex items-center justify-between p-1.5 px-2 rounded-lg hover:bg-surface cursor-pointer text-xs transition-colors"
                      onClick={() => {
                        wrapText('createCampTemplateTextarea', campTemplate, setCampTemplate, '*');
                        setCampFormatOpen(false);
                      }}
                    >
                      <code class="text-accent font-mono font-semibold">*text*</code>
                      <strong class="text-text-main">Bold</strong>
                    </div>
                    <div
                      class="flex items-center justify-between p-1.5 px-2 rounded-lg hover:bg-surface cursor-pointer text-xs transition-colors"
                      onClick={() => {
                        wrapText('createCampTemplateTextarea', campTemplate, setCampTemplate, '_');
                        setCampFormatOpen(false);
                      }}
                    >
                      <code class="text-accent font-mono font-semibold">_text_</code>
                      <em class="text-text-main">Italic</em>
                    </div>
                    <div
                      class="flex items-center justify-between p-1.5 px-2 rounded-lg hover:bg-surface cursor-pointer text-xs transition-colors"
                      onClick={() => {
                        wrapText('createCampTemplateTextarea', campTemplate, setCampTemplate, '~');
                        setCampFormatOpen(false);
                      }}
                    >
                      <code class="text-accent font-mono font-semibold">~text~</code>
                      <span class="line-through text-text-main">Strikethrough</span>
                    </div>
                    <div
                      class="flex items-center justify-between p-1.5 px-2 rounded-lg hover:bg-surface cursor-pointer text-xs transition-colors"
                      onClick={() => {
                        wrapText(
                          'createCampTemplateTextarea',
                          campTemplate,
                          setCampTemplate,
                          '```'
                        );
                        setCampFormatOpen(false);
                      }}
                    >
                      <code class="text-accent font-mono font-semibold">```text```</code>
                      <span class="font-mono text-text-main text-[11px]">Monospace</span>
                    </div>
                  </div>
                </Show>
              </div>
            </div>
          </div>

          {/* Metadata Word & Character Count Bar */}
          <div class="flex items-center text-[11px] text-text-muted mt-1.5 px-1 tabular-nums">
            <span>
              {campTemplate().length} characters •{' '}
              {campTemplate().trim() ? campTemplate().trim().split(/\s+/).length : 0} words
            </span>
          </div>
          <SenderNameHint
            class="mt-2"
            senderIds={campAccounts()}
            usesSenderVar={/\{\{?\s*sender_(first_)?name\s*\}\}?/i.test(campTemplate())}
          />
        </Show>

        {/* 2. AUTHENTIC WHATSAPP CHAT PREVIEW TAB */}
        <Show when={campTab() === 'preview'}>
          <div class="rounded-xl border border-border-light bg-bg overflow-hidden flex flex-col min-h-[240px] max-h-[380px] relative p-3">
            <div class="flex-1 flex flex-col justify-between overflow-y-auto pr-1">
              {/* Centered Date Badge */}
              <div class="self-center my-1 px-3 py-0.5 rounded-md bg-card/90 border border-border-light text-[11px] text-text-muted font-medium shadow-xs">
                Today
              </div>

              {/* WhatsApp Outgoing Speech Bubble */}
              <div class="max-w-[88%] self-end mt-auto mb-1 w-full flex flex-col items-end">
                <Show
                  when={campAttachmentsList().length > 0 || campTemplate().trim().length > 0}
                  fallback={
                    <div class="bg-card border border-border-light text-text-muted p-4 rounded-xl text-xs text-center italic w-full">
                      Nothing to preview yet. Write a message or attach a file in Editor.
                    </div>
                  }
                >
                  <div class="bg-wa-bubble text-text-main p-2.5 px-3 rounded-2xl rounded-tr-xs shadow-md text-xs leading-relaxed break-words space-y-1.5 max-w-full">
                    {/* Photos Grid in Chat Bubble */}
                    <Show
                      when={campAttachmentsList().some(
                        (a) => a.sendAs !== 'document' && a.mimeType.startsWith('image/')
                      )}
                    >
                      <div
                        class={[
                          'rounded-xl overflow-hidden mb-1 gap-1 bg-black/20 border border-black/10',
                          campAttachmentsList().filter(
                            (a) => a.sendAs !== 'document' && a.mimeType.startsWith('image/')
                          ).length === 1
                            ? 'flex items-center justify-center max-h-52'
                            : 'grid grid-cols-2 max-h-56'
                        ]}
                      >
                        <For
                          each={campAttachmentsList().filter(
                            (a) => a.sendAs !== 'document' && a.mimeType.startsWith('image/')
                          )}
                        >
                          {(att) => (
                            <div class="relative overflow-hidden aspect-square flex items-center justify-center bg-black/20">
                              <img
                                src={att.previewUrl ?? att.blobUrl}
                                alt="Attached photo"
                                class="w-full h-full object-cover"
                              />
                            </div>
                          )}
                        </For>
                      </div>
                    </Show>

                    {/* Playable Video Preview directly inside WhatsApp Bubble */}
                    <For
                      each={campAttachmentsList().filter(
                        (a) => a.sendAs !== 'document' && a.mimeType.startsWith('video/')
                      )}
                    >
                      {(att) => (
                        <div class="relative rounded-xl overflow-hidden max-h-52 bg-black flex items-center justify-center border border-black/20 mb-1 shadow-md">
                          <video
                            src={att.blobUrl}
                            poster={
                              att.thumbnailB64
                                ? `data:image/jpeg;base64,${att.thumbnailB64}`
                                : undefined
                            }
                            controls
                            preload="metadata"
                            playsinline
                            class="w-full h-auto max-h-48 rounded-xl object-contain bg-black cursor-pointer"
                          />
                        </div>
                      )}
                    </For>

                    {/* Document / Raw File Attachments */}
                    <For
                      each={campAttachmentsList().filter(
                        (a) =>
                          a.sendAs === 'document' ||
                          (!a.mimeType.startsWith('image/') && !a.mimeType.startsWith('video/'))
                      )}
                    >
                      {(att) => (
                        <div class="p-2 px-2.5 rounded-xl bg-card/90 border border-border-light flex items-center gap-2 mb-1">
                          <div class="w-8 h-8 rounded-lg bg-surface border border-border-light flex items-center justify-center text-info shrink-0">
                            <FileText size={16} />
                          </div>
                          <div class="min-w-0 flex-1">
                            <strong class="text-xs text-text-main block truncate leading-tight">
                              {att.fileName}
                            </strong>
                            <span class="text-[11px] text-text-muted block mt-0.5 tabular-nums">
                              {(att.fileSize / 1024).toFixed(1)} KB &bull;{' '}
                              {att.fileName.split('.').pop()?.toUpperCase()}
                            </span>
                          </div>
                        </div>
                      )}
                    </For>

                    {/* Formatted Template Text with {name} and {phone} interpolated and WhatsApp markdown */}
                    <Show when={campTemplate().trim().length > 0}>
                      <div
                        class="leading-relaxed m-0 text-xs break-words"
                        // eslint-disable-next-line solid/no-innerhtml -- formatWhatsAppText escapes &, < and > before adding its markup
                        innerHTML={formatWhatsAppText(
                          campTemplate(),
                          'Budi',
                          '+62 812-3456-7890',
                          sampleSenderName()
                        )}
                      />
                    </Show>

                    {/* Outgoing Message Timestamp & Double Blue Ticks */}
                    <div class="flex items-center justify-end gap-1.5 mt-1 text-[11px] text-text-secondary tabular-nums">
                      <span>
                        {new Date().toLocaleTimeString([], {
                          hour: '2-digit',
                          minute: '2-digit'
                        })}
                      </span>
                      <CheckCheck size={14} class="text-info" />
                    </div>
                  </div>
                </Show>
              </div>
            </div>
          </div>
        </Show>
      </div>

      {/* 4. Delay between messages */}
      <div>
        <div class="flex items-center justify-between mb-1.5">
          <span class={LABEL_CLASS}>Delay between messages</span>
          <Show when={!delayRangeError(minDelay(), maxDelay())}>
            <span class="text-[11px] text-text-muted tabular-nums whitespace-nowrap">
              about {(minDelay() + maxDelay()) / 2}s each
            </span>
          </Show>
        </div>
        <p class="text-[11px] text-text-muted m-0 mb-2.5 leading-snug">
          Each message waits a random time in this range.
        </p>
        <DelayRangeFields
          min={minDelay()}
          max={maxDelay()}
          onChange={(min, max) => {
            setCampMinDelay(Number.isNaN(min) ? '' : String(min));
            setCampMaxDelay(Number.isNaN(max) ? '' : String(max));
          }}
        />
      </div>
      <div class="modal-footer">
        <span
          aria-live="polite"
          class={['text-xs', blocker() ? 'text-text-muted' : 'text-text-main']}
        >
          {blocker() || 'Ready to create as a draft'}
        </span>
        <div class="ml-auto flex items-center gap-2">
          <button
            class="btn-cancel leading-(--text-xs--line-height) focus-ring"
            onClick={() => props.onClose()}
          >
            Cancel
          </button>
          <button
            class="btn-accent leading-(--text-xs--line-height) focus-ring"
            disabled={!!blocker()}
            onClick={async () => {
              const name = campName().trim();
              if (blocker()) return;
              try {
                const selectedAccs = campAccounts();
                const accPayload =
                  selectedAccs.length === 0
                    ? accounts()[0]?.account_id || 'default'
                    : selectedAccs.length === accounts().length
                      ? 'all'
                      : selectedAccs.join(', ');

                const res = await fetch('/api/campaigns/create', {
                  method: 'POST',
                  headers: { 'Content-Type': 'application/json' },
                  body: JSON.stringify({
                    name,
                    template_body: campTemplate(),
                    account_id: accPayload,
                    accounts: selectedAccs,
                    files: campAttachmentsList().map((a) => ({
                      file_name: a.fileName,
                      file_data: a.fileDataB64,
                      mime_type: a.mimeType,
                      send_as: a.sendAs,
                      thumbnail_data: a.thumbnailB64
                    })),
                    min_delay_secs: minDelay(),
                    max_delay_secs: maxDelay()
                  })
                });
                const data = await res.json();
                if (data.id) {
                  showToast(`Campaign '${name}' created`, 'success');
                  await fetchCampaigns();
                  switchView('campaign-detail', data.id);
                  setActiveModal(null);
                } else {
                  showToast(data.error || 'Could not create the campaign', 'error');
                }
              } catch (e: unknown) {
                const msg = e instanceof Error ? e.message : String(e);
                showToast(`Could not reach Wasche: ${msg}`, 'error');
              }
            }}
          >
            <Plus size={14} />
            <span>Create campaign</span>
          </button>
        </div>
      </div>
    </div>
  );
}
