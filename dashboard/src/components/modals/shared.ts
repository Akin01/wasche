import { createSignal } from 'solid-js';

export const [campName, setCampName] = createSignal('');
export const [campAccounts, setCampAccounts] = createSignal<string[]>([]);
export const [campTemplate, setCampTemplate] = createSignal(
  'Hello {name}, this is an automated announcement.'
);
export const [campMinDelay, setCampMinDelay] = createSignal('20');
export const [campMaxDelay, setCampMaxDelay] = createSignal('45');
export const [campAttachmentsList, setCampAttachmentsList] = createSignal<ModalAttachment[]>([]);
export const [campTab, setCampTab] = createSignal<'editor' | 'preview'>('editor');

export const [dmJid, setDmJid] = createSignal('');
export const [dmAccount, setDmAccount] = createSignal('');
export const [dmMessage, setDmMessage] = createSignal('');
export const [dmAttachmentsList, setDmAttachmentsList] = createSignal<ModalAttachment[]>([]);
export const [dmTab, setDmTab] = createSignal<'editor' | 'preview'>('editor');

export interface ModalAttachment {
  fileName: string;
  fileDataB64: string;
  mimeType: string;
  thumbnailB64?: string;
  sendAs: 'media' | 'document';
  fileSize: number;
  blobUrl?: string;
  /** Small copy of a photo for on-screen previews (never sent); see `imagePreviewUrl`. */
  previewUrl?: string;
}

/** Frees an attachment's object URLs once it is removed or sent. */
export function releaseAttachment(att: ModalAttachment) {
  if (att.blobUrl?.startsWith('blob:')) URL.revokeObjectURL(att.blobUrl);
  if (att.previewUrl) URL.revokeObjectURL(att.previewUrl);
}

export const EMOJIS = [
  '👍',
  '❤️',
  '🔥',
  '👏',
  '🙏',
  '🎉',
  '😊',
  '🚀',
  '✅',
  '✨',
  '💯',
  '👋',
  '⭐',
  '🤝',
  '💼',
  '📌',
  '🔔',
  '📢',
  '🎁',
  '⚡',
  '💬',
  '📱',
  '📦',
  '🎯'
];

export const TAGS = [
  { label: 'Name', token: '{name}' },
  { label: 'Phone', token: '{phone}' },
  { label: 'First name', token: '{first_name}' },
  { label: 'Custom', token: '{key}' }
];

// HD is a property of the file: WhatsApp's standard quality caps photos at 1600 px on the
// long side and videos at 480p, so anything larger goes out in HD. The editors downscale to
// these sizes when HD is off, and read the HD state back from the file when reopened.
export const SD_PHOTO_LONG_SIDE = 1600;
export const HD_PHOTO_LONG_SIDE = 4096;
export const SD_VIDEO_SHORT_SIDE = 480;
export const isHdPhoto = (w: number, h: number) => Math.max(w, h) > SD_PHOTO_LONG_SIDE;
export const isHdVideo = (w: number, h: number) => Math.min(w, h) > SD_VIDEO_SHORT_SIDE;

// Buttons shared by the photo editor, video trimmer and attachment list. `!` beats the
// unlayered global `button` styles in global.css. Segmented choices use `Segmented.tsx`.
export const ICON_BTN =
  'w-8 h-8 p-0! rounded-lg! flex items-center justify-center border! border-[#2a3942]! bg-[#202c33]! text-[#d1d7db]! hover:text-[#e9edef]! hover:bg-[#2a3942]! disabled:opacity-40 disabled:cursor-default disabled:hover:bg-[#202c33]! cursor-pointer outline-none focus-visible:ring-2 focus-visible:ring-accent/70';
/** Secondary text button with an optional icon. */
export const GHOST_BTN =
  'h-7 px-2.5 rounded-md! text-xs! font-medium! flex items-center gap-1.5 cursor-pointer border! border-[#2a3942]! bg-[#202c33]! text-[#d1d7db]! hover:text-[#e9edef]! hover:bg-[#2a3942]! disabled:opacity-40 disabled:cursor-default outline-none focus-visible:ring-2 focus-visible:ring-accent/70';
export const PRIMARY_BTN =
  'h-7 px-3 rounded-md! text-xs! font-semibold! flex items-center gap-1.5 cursor-pointer border! border-[#00a884]! bg-[#00a884]! text-[#0b141a]! hover:bg-[#02906f]! disabled:opacity-40 disabled:cursor-default outline-none focus-visible:ring-2 focus-visible:ring-white/70';
/** Message composer tool (attach, emoji, formatting); `on` while files are attached or its popover is open. */
export const composerBtn = (on: boolean) =>
  `relative w-7 h-7 p-0! rounded-lg! flex items-center justify-center border! cursor-pointer outline-none focus-visible:ring-2 focus-visible:ring-accent/70 ${
    on
      ? 'border-[#00a884]/60! bg-[#202c33]! text-[#00a884]!'
      : 'border-[#2a3942]! bg-[#111b21]! text-[#8696a0]! hover:text-[#e9edef]! hover:bg-[#202c33]!'
  }`;
/** Count badge on a composer tool. */
export const COMPOSER_BADGE =
  'absolute -top-1.5 -right-1.5 min-w-4 h-4 px-1 bg-[#00a884] text-[#111b21] text-[11px] leading-none font-bold tabular-nums rounded-full flex items-center justify-center ring-2 ring-[#111b21]';
/** Pressed-state toggle such as HD. */
export const toggleState = (on: boolean) =>
  on
    ? 'bg-[#00a884]/15! border-[#00a884]/50! text-[#00a884]!'
    : 'bg-[#202c33]! border-[#2a3942]! text-[#8696a0]! hover:text-[#e9edef]!';

export function formatBytes(bytes: number) {
  if (bytes === 0) return '0 B';
  const k = 1024;
  const sizes = ['B', 'KB', 'MB', 'GB'];
  const i = Math.floor(Math.log(bytes) / Math.log(k));
  return `${parseFloat((bytes / Math.pow(k, i)).toFixed(1))} ${sizes[i]}`;
}

export function formatWhatsAppText(
  raw: string,
  sampleName = 'Budi',
  samplePhone = '+62 812-3456-7890'
) {
  if (!raw) return '';
  let text = raw
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/\{\{name\}\}|\{name\}/gi, sampleName)
    .replace(/\{\{phone\}\}|\{phone\}/gi, samplePhone);
  text = text.replace(
    /```([\s\S]*?)```/g,
    '<code style="background:rgba(0,0,0,0.35); padding:2px 6px; border-radius:4px; font-family:monospace; font-size:11.5px; display:inline-block; margin:2px 0;">$1</code>'
  );
  text = text.replace(
    /`([^`\n]+)`/g,
    '<code style="background:rgba(0,0,0,0.35); padding:1px 5px; border-radius:3px; font-family:monospace; font-size:11.5px;">$1</code>'
  );
  text = text.replace(
    /(?<!\w)\*([^\s*](?:[\s\S]*?[^\s*])?)\*(?!\w)/g,
    '<strong style="font-weight:700;">$1</strong>'
  );
  text = text.replace(
    /(?<!\w)_([^\s_](?:[\s\S]*?[^\s_])?)_(?!\w)/g,
    '<em style="font-style:italic;">$1</em>'
  );
  text = text.replace(
    /(?<!\w)~([^\s~](?:[\s\S]*?[^\s~])?)~(?!\w)/g,
    '<del style="text-decoration:line-through; opacity:0.85;">$1</del>'
  );
  text = text.replace(/\r?\n/g, '<br/>');
  return text;
}

export function wrapText(
  textareaId: string,
  getter: () => string,
  setter: (val: string) => void,
  wrapper: string
) {
  const textarea = document.getElementById(textareaId) as HTMLTextAreaElement | null;
  const cur = getter();
  if (!textarea) return;
  const start = textarea.selectionStart;
  const end = textarea.selectionEnd;
  const selected = cur.substring(start, end);
  let nextText = '';
  if (selected.length > 0) {
    nextText = cur.substring(0, start) + `${wrapper}${selected}${wrapper}` + cur.substring(end);
  } else {
    nextText = cur.substring(0, start) + `${wrapper}text${wrapper}` + cur.substring(end);
  }
  setter(nextText);
  setTimeout(() => {
    textarea.focus();
    textarea.setSelectionRange(start + wrapper.length, end + wrapper.length);
  }, 10);
}

export function insertToken(
  textareaId: string,
  getter: () => string,
  setter: (val: string) => void,
  token: string
) {
  const textarea = document.getElementById(textareaId) as HTMLTextAreaElement | null;
  const cur = getter();
  if (!textarea) {
    setter(cur + token);
    return;
  }
  const start = textarea.selectionStart;
  const end = textarea.selectionEnd;
  const nextText = cur.substring(0, start) + token + cur.substring(end);
  setter(nextText);
  setTimeout(() => {
    textarea.focus();
    const pos = start + token.length;
    textarea.setSelectionRange(pos, pos);
  }, 10);
}

/** The file as base64, encoded natively off the main thread (a JS byte loop froze the page ~1.5 s per 12 MB). */
function readBase64(file: File): Promise<string> {
  const { promise, resolve, reject } = Promise.withResolvers<string>();
  const reader = new FileReader();
  reader.onload = () => {
    const url = reader.result as string;
    resolve(url.slice(url.indexOf(',') + 1));
  };
  reader.onerror = () => reject(reader.error);
  reader.readAsDataURL(file);
  return promise;
}

/** Short and long side limits of an on-screen photo preview, in pixels. */
const PREVIEW_SHORT_SIDE = 480;
const PREVIEW_LONG_SIDE = 4096;

/**
 * A small copy of a photo, decoded and scaled off the main thread. Showing the original instead
 * makes the browser decode the full image on the page (hundreds of ms for a large photo), and an
 * image past the GPU texture size can be decoded again whenever its tile repaints, e.g. on hover.
 * `undefined` when the browser cannot decode the file.
 */
async function imagePreviewUrl(image: Blob): Promise<string | undefined> {
  try {
    const full = await createImageBitmap(image);
    const scale = Math.min(
      1,
      PREVIEW_SHORT_SIDE / Math.min(full.width, full.height),
      PREVIEW_LONG_SIDE / Math.max(full.width, full.height)
    );
    const width = Math.max(1, Math.round(full.width * scale));
    const height = Math.max(1, Math.round(full.height * scale));
    const small = await createImageBitmap(full, {
      resizeWidth: width,
      resizeHeight: height,
      resizeQuality: 'medium'
    });
    full.close();
    const canvas = new OffscreenCanvas(width, height);
    canvas.getContext('2d')!.drawImage(small, 0, 0);
    small.close();
    // WebP keeps transparency; browsers that cannot encode it return PNG.
    return URL.createObjectURL(await canvas.convertToBlob({ type: 'image/webp', quality: 0.85 }));
  } catch {
    return undefined;
  }
}

export async function processAttachmentFile(
  file: File,
  forcedMode: 'media' | 'document'
): Promise<ModalAttachment> {
  const fileName = file.name;
  const mimeType = file.type || 'application/octet-stream';
  const isVideo = mimeType.startsWith('video/');
  const previewUrl = mimeType.startsWith('image/') ? await imagePreviewUrl(file) : undefined;

  const base64Data = await readBase64(file);
  const blobUrl = URL.createObjectURL(file);

  let thumbnailB64: string | undefined;
  if (isVideo) {
    try {
      const vid = document.createElement('video');
      vid.src = blobUrl;
      const { promise: pLoaded, resolve: rLoaded } = Promise.withResolvers<void>();
      vid.onloadeddata = () => rLoaded();
      setTimeout(rLoaded, 600);
      await pLoaded;

      vid.currentTime = 0.5;
      const { promise: pSeeked, resolve: rSeeked } = Promise.withResolvers<void>();
      vid.onseeked = () => rSeeked();
      setTimeout(rSeeked, 600);
      await pSeeked;
      const canvas = document.createElement('canvas');
      canvas.width = 160;
      canvas.height = 100;
      const ctx = canvas.getContext('2d');
      ctx?.drawImage(vid, 0, 0, 160, 100);
      thumbnailB64 = canvas.toDataURL('image/jpeg', 0.8).split(',')[1];
    } catch {}
  }

  return {
    fileName,
    fileDataB64: base64Data,
    mimeType,
    thumbnailB64,
    sendAs: forcedMode,
    fileSize: file.size,
    blobUrl,
    previewUrl
  };
}

/**
 * Reads files in order (one at a time, to keep memory flat), each as an attachment sent as
 * `mode`. `auto` sends photos and videos as media and anything else as a document, like the two
 * pickers; it is used for dropped and pasted files.
 */
export async function readAttachmentFiles(
  files: Iterable<File> | null,
  mode: 'media' | 'document' | 'auto'
): Promise<ModalAttachment[]> {
  const out: ModalAttachment[] = [];
  for (const file of files ?? []) {
    const as = mode !== 'auto' ? mode : /^(image|video)\//.test(file.type) ? 'media' : 'document';
    out.push(await processAttachmentFile(file, as));
  }
  return out;
}

/** What the video trimmer hands back: the span to keep, and whether to drop audio or keep HD. */
export interface TrimSelection {
  startTime: number;
  endTime: number;
  mute: boolean;
  preserveHd: boolean;
}

/** A staged photo replaced by its Photo Studio edit, which is always a JPEG. */
export async function withEditedPhoto(
  att: ModalAttachment,
  editedDataUrl: string,
  thumbnailB64?: string
): Promise<ModalAttachment> {
  const fileDataB64 = editedDataUrl.split(',')[1] ?? '';
  const edited = await (await fetch(editedDataUrl)).blob();
  return {
    ...att,
    fileName: `${att.fileName.replace(/\.[^.]*$/, '')}.jpg`,
    fileDataB64,
    mimeType: 'image/jpeg',
    blobUrl: URL.createObjectURL(edited),
    previewUrl: await imagePreviewUrl(edited),
    thumbnailB64: thumbnailB64 || att.thumbnailB64,
    fileSize: edited.size
  };
}

/** A staged video trimmed by the daemon (`POST /api/trim-video`, ffmpeg); throws with the reason. */
export async function trimStagedVideo(
  att: ModalAttachment,
  selection: TrimSelection
): Promise<ModalAttachment> {
  const res = await fetch('/api/trim-video', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    signal: AbortSignal.timeout(65_000),
    body: JSON.stringify({
      file_name: att.fileName,
      file_data: att.fileDataB64,
      start_time: selection.startTime,
      end_time: selection.endTime,
      mute: selection.mute,
      preserve_hd: selection.preserveHd
    })
  });
  const data = await res.json().catch(() => ({}));
  if (!data.success || !data.file_data) throw new Error(data.error || `HTTP ${res.status}`);
  const bytes = Uint8Array.from(atob(data.file_data), (c) => c.charCodeAt(0));
  return {
    ...att,
    fileName: data.file_name || att.fileName,
    fileDataB64: data.file_data,
    fileSize: data.file_size || bytes.length,
    thumbnailB64: data.thumbnail_data || att.thumbnailB64,
    mimeType: 'video/mp4',
    blobUrl: URL.createObjectURL(new Blob([bytes], { type: 'video/mp4' }))
  };
}

/** Attachments in the `POST /api/messages/send` body shape. */
export const toSendAttachments = (list: ModalAttachment[]) =>
  list.map((a) => ({
    file_name: a.fileName,
    file_data: a.fileDataB64,
    mime_type: a.mimeType,
    send_as: a.sendAs,
    thumbnail_data: a.thumbnailB64
  }));
