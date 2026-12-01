import { createSignal, onSettled, Show, For } from 'solid-js';
import { showToast, setActiveModal, saveEditedPhoto, activeModal } from '../store';
import {
  Paintbrush,
  Crop,
  Sparkles,
  Type,
  Undo2,
  RotateCw,
  RotateCcw,
  Check,
  Trash2,
  X
} from '../../icons';
import {
  GHOST_BTN,
  HD_PHOTO_LONG_SIDE,
  ICON_BTN,
  isHdPhoto,
  PRIMARY_BTN,
  SD_PHOTO_LONG_SIDE,
  toggleState
} from './shared';
import Segmented from '../Segmented';

/** A text layer over the photo, kept editable until the photo is saved. */
interface TextSticker {
  id: number;
  text: string;
  /** Center, as fractions of the canvas. */
  x: number;
  y: number;
  color: string;
}

export default function PhotoStudioModal(props: {
  data: {
    imageUrl: string;
    onSave?: (editedDataUrl: string, thumbnailB64?: string) => void | Promise<void>;
    campaignId?: number;
    fileName?: string;
    returnToDirectMessage?: boolean;
    returnToCreateCampaign?: boolean;
  };
  onClose: () => void;
}) {
  const [photoCanvasRef, setPhotoCanvasRef] = createSignal<HTMLCanvasElement | null>(null);
  const [photoOriginalImg, setPhotoOriginalImg] = createSignal<HTMLImageElement | null>(null);
  const [photoTool, setPhotoTool] = createSignal<'brush' | 'crop' | 'filter' | 'text'>('brush');
  const [brushColor, setBrushColor] = createSignal('#25d366');
  const [brushSize, setBrushSize] = createSignal(7);
  const [cropRatio, setCropRatio] = createSignal<'free' | '1:1' | '4:5' | '16:9'>('free');
  const [cropBox, setCropBox] = createSignal({ x: 5, y: 5, w: 90, h: 90 });
  const [photoFilter, setPhotoFilter] = createSignal<'normal' | 'vivid' | 'bw' | 'warm' | 'cool'>(
    'normal'
  );
  /** Text layers: moved, re-typed and deleted freely; drawn into the image only on save. */
  const [stickers, setStickers] = createSignal<TextSticker[]>([]);
  const [selectedId, setSelectedId] = createSignal<number | null>(null);
  /** Text typed while no layer is selected; "Add text" turns it into a layer. */
  const [draft, setDraft] = createSignal('');
  let stickerSeq = 0;
  let textInputRef: HTMLInputElement | undefined;
  /** On-screen width of the canvas, to size the layers like the saved text. */
  const [displayW, setDisplayW] = createSignal(0);
  let canvasObserver: ResizeObserver | undefined;
  const [isSavingPhoto, setIsSavingPhoto] = createSignal(false);
  const [photoPreserveHd, setPhotoPreserveHd] = createSignal(true);
  /** HD only means something when the original is larger than standard quality. */
  const canHd = () => {
    const img = photoOriginalImg();
    return !!img && isHdPhoto(img.naturalWidth, img.naturalHeight);
  };
  const [photoHistory, setPhotoHistory] = createSignal<ImageData[]>([]);
  const [isDrawing, setIsDrawing] = createSignal(false);
  const [dims, setDims] = createSignal<{ w: number; h: number } | null>(null);
  let currentLoadedImg: HTMLImageElement | null = null;

  const syncDims = () => {
    const c = photoCanvasRef();
    if (c) setDims({ w: c.width, h: c.height });
  };
  /** The first snapshot is the loaded photo; anything after it can be undone. */
  const canUndo = () => photoHistory().length > 1;

  const pushPhotoHistory = () => {
    const canvas = photoCanvasRef();
    if (!canvas) return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;
    try {
      const imgData = ctx.getImageData(0, 0, canvas.width, canvas.height);
      setPhotoHistory((prev) => [...prev.slice(-10), imgData]);
    } catch {}
  };

  /** Restores the snapshot taken right before the last change. */
  const undoPhoto = () => {
    const hist = photoHistory();
    if (hist.length <= 1) return;
    const canvas = photoCanvasRef();
    if (!canvas) return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;
    const prev = hist[hist.length - 1];
    canvas.width = prev.width;
    canvas.height = prev.height;
    ctx.putImageData(prev, 0, 0);
    setPhotoHistory(hist.slice(0, -1));
    syncDims();
  };

  /** `hd` is passed in: a value just set on `photoPreserveHd` may not be readable yet. */
  const renderImageToCanvas = (
    img: HTMLImageElement,
    canvasEl?: HTMLCanvasElement | null,
    hd: boolean = photoPreserveHd()
  ) => {
    const canvas = canvasEl || photoCanvasRef();
    if (!canvas || !img) return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;

    let w = img.naturalWidth || img.width || 800;
    let h = img.naturalHeight || img.height || 600;
    const maxDim = hd ? HD_PHOTO_LONG_SIDE : SD_PHOTO_LONG_SIDE;
    if (w > maxDim || h > maxDim) {
      if (w > h) {
        h = Math.round((h * maxDim) / w);
        w = maxDim;
      } else {
        w = Math.round((w * maxDim) / h);
        h = maxDim;
      }
    }
    canvas.width = w;
    canvas.height = h;
    ctx.clearRect(0, 0, w, h);
    ctx.drawImage(img, 0, 0, w, h);
    try {
      const initial = ctx.getImageData(0, 0, w, h);
      setPhotoHistory([initial]);
    } catch (e) {
      console.warn('Initial photo snapshot warning', e);
    }
    setDims({ w, h });
  };

  const resetPhoto = (hd: boolean = photoPreserveHd()) => {
    const img = photoOriginalImg() || currentLoadedImg;
    const canvas = photoCanvasRef();
    if (!img || !canvas) return;
    renderImageToCanvas(img, canvas, hd);
    setPhotoFilter('normal');
    setCropRatio('free');
    setStickers([]);
    setSelectedId(null);
  };

  const initPhotoCanvas = (imageUrl: string, canvasEl?: HTMLCanvasElement | null) => {
    const img = new window.Image();
    img.crossOrigin = 'anonymous';
    // A photo saved without HD reopens without HD: the state comes from its size.
    const onLoaded = (loaded: HTMLImageElement) => {
      currentLoadedImg = loaded;
      setPhotoOriginalImg(loaded);
      const hd = isHdPhoto(loaded.naturalWidth, loaded.naturalHeight);
      setPhotoPreserveHd(hd);
      renderImageToCanvas(loaded, canvasEl, hd);
    };
    img.onload = () => onLoaded(img);
    img.onerror = () => {
      const fallbackImg = new window.Image();
      fallbackImg.onload = () => onLoaded(fallbackImg);
      fallbackImg.src = imageUrl;
    };
    img.src = imageUrl;
  };

  const rotatePhoto90 = () => {
    const canvas = photoCanvasRef();
    if (!canvas) return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;

    pushPhotoHistory();
    const offscreen = document.createElement('canvas');
    offscreen.width = canvas.width;
    offscreen.height = canvas.height;
    const offCtx = offscreen.getContext('2d');
    offCtx?.drawImage(canvas, 0, 0);

    const oldW = canvas.width;
    const oldH = canvas.height;
    canvas.width = oldH;
    canvas.height = oldW;

    ctx.translate(canvas.width / 2, canvas.height / 2);
    ctx.rotate((90 * Math.PI) / 180);
    ctx.drawImage(offscreen, -oldW / 2, -oldH / 2);
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    syncDims();
    // Layers turn with the photo: a point (x, y) lands at (1 - y, x).
    setStickers((list) => list.map((s) => ({ ...s, x: 1 - s.y, y: s.x })));
  };

  const snapCropRatio = (ratio: 'free' | '1:1' | '4:5' | '16:9') => {
    setCropRatio(ratio);
    const canvas = photoCanvasRef();
    if (!canvas) return;
    const curW = canvas.width;
    const curH = canvas.height;

    if (ratio === 'free') {
      setCropBox({ x: 5, y: 5, w: 90, h: 90 });
      return;
    }

    // From the argument: reading cropRatio() right after setting it returns the old value.
    const targetRatio = cropRatioValue(ratio) ?? 1;

    const canvasAspect = curW / curH;
    let boxW = 80;
    let boxH = 80;

    if (canvasAspect > targetRatio) {
      boxH = 80;
      boxW = (boxH * targetRatio) / canvasAspect;
    } else {
      boxW = 80;
      boxH = (boxW / targetRatio) * canvasAspect;
    }

    // Unrounded: rounding the percentages put the snapped box slightly off its ratio.
    setCropBox({ x: (100 - boxW) / 2, y: (100 - boxH) / 2, w: boxW, h: boxH });
  };

  const applyCropNow = () => {
    const canvas = photoCanvasRef();
    if (!canvas) return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;

    pushPhotoHistory();
    const box = cropBox();
    const pixelX = Math.round((box.x / 100) * canvas.width);
    const pixelY = Math.round((box.y / 100) * canvas.height);
    const pixelW = Math.max(20, Math.round((box.w / 100) * canvas.width));
    const pixelH = Math.max(20, Math.round((box.h / 100) * canvas.height));

    const croppedData = ctx.getImageData(pixelX, pixelY, pixelW, pixelH);
    canvas.width = pixelW;
    canvas.height = pixelH;
    ctx.putImageData(croppedData, 0, 0);

    setCropBox({ x: 5, y: 5, w: 90, h: 90 });
    syncDims();
    // Keep layers over the same spot of the photo; ones cut off are pulled back to the edge.
    const clamp = (v: number) => Math.max(0, Math.min(1, v));
    setStickers((list) =>
      list.map((s) => ({
        ...s,
        x: clamp((s.x * 100 - box.x) / box.w),
        y: clamp((s.y * 100 - box.y) / box.h)
      }))
    );
    showToast('Crop applied', 'success');
  };

  /** Width / height of a crop ratio, or null for free. */
  const cropRatioValue = (r = cropRatio()) =>
    r === '1:1' ? 1 : r === '4:5' ? 4 / 5 : r === '16:9' ? 16 / 9 : null;

  /**
   * Corner drag with the opposite corner fixed. With a ratio chosen the box keeps it: the size
   * follows whichever axis the pointer moved further (growing or shrinking), then fits the photo.
   * The box is in percent of the photo, so the ratio is converted with the photo's own aspect.
   */
  const handleCornerResize = (e: PointerEvent, corner: 'tl' | 'tr' | 'bl' | 'br') => {
    e.stopPropagation();
    const target = e.currentTarget as HTMLElement;
    try {
      target.setPointerCapture(e.pointerId);
    } catch {}
    const cropContainer = target.closest('.pointer-events-auto') as HTMLElement;
    if (!cropContainer) return;
    const rect = cropContainer.getBoundingClientRect();
    const startX = e.clientX;
    const startY = e.clientY;
    const init = { ...cropBox() };
    const signX = corner === 'tr' || corner === 'br' ? 1 : -1;
    const signY = corner === 'bl' || corner === 'br' ? 1 : -1;
    const anchorX = signX > 0 ? init.x : init.x + init.w;
    const anchorY = signY > 0 ? init.y : init.y + init.h;
    const availW = signX > 0 ? 100 - anchorX : anchorX;
    const availH = signY > 0 ? 100 - anchorY : anchorY;
    const MIN = 10;
    const ratio = cropRatioValue();
    // h% = w% * k keeps the pixel ratio: (w% * W) / (h% * H) = ratio.
    const k = ratio ? rect.width / (ratio * rect.height) : 1;

    const onMove = (ev: PointerEvent) => {
      const dx = ((ev.clientX - startX) / rect.width) * 100;
      const dy = ((ev.clientY - startY) / rect.height) * 100;
      let w = init.w + signX * dx;
      let h = init.h + signY * dy;
      if (ratio) {
        w = Math.abs(w - init.w) >= Math.abs(h / k - init.w) ? w : h / k;
        w = Math.min(w, availW, availH / k);
        w = Math.max(w, Math.min(Math.max(MIN, MIN / k), availW, availH / k));
        h = w * k;
      } else {
        w = Math.max(MIN, Math.min(availW, w));
        h = Math.max(MIN, Math.min(availH, h));
      }
      setCropBox({
        x: signX > 0 ? anchorX : anchorX - w,
        y: signY > 0 ? anchorY : anchorY - h,
        w,
        h
      });
    };

    const onUp = () => {
      window.removeEventListener('pointermove', onMove);
      window.removeEventListener('pointerup', onUp);
    };
    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', onUp);
  };

  const applyPhotoFilter = (filter: 'normal' | 'vivid' | 'bw' | 'warm' | 'cool') => {
    setPhotoFilter(filter);
    const canvas = photoCanvasRef();
    const img = photoOriginalImg() || currentLoadedImg;
    if (!canvas || !img) return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;

    if (filter === 'normal') {
      resetPhoto();
      return;
    }

    pushPhotoHistory();
    ctx.drawImage(img, 0, 0, canvas.width, canvas.height);
    const imgData = ctx.getImageData(0, 0, canvas.width, canvas.height);
    const d = imgData.data;

    for (let i = 0; i < d.length; i += 4) {
      const r = d[i];
      const g = d[i + 1];
      const b = d[i + 2];

      if (filter === 'bw') {
        const gray = Math.round(0.299 * r + 0.587 * g + 0.114 * b);
        d[i] = gray;
        d[i + 1] = gray;
        d[i + 2] = gray;
      } else if (filter === 'vivid') {
        d[i] = Math.min(255, Math.max(0, (r - 128) * 1.35 + 128 + 20));
        d[i + 1] = Math.min(255, Math.max(0, (g - 128) * 1.35 + 128 + 20));
        d[i + 2] = Math.min(255, Math.max(0, (b - 128) * 1.35 + 128 + 20));
      } else if (filter === 'warm') {
        d[i] = Math.min(255, r + 35);
        d[i + 1] = Math.min(255, g + 15);
        d[i + 2] = Math.max(0, b - 20);
      } else if (filter === 'cool') {
        d[i] = Math.max(0, r - 20);
        d[i + 1] = Math.min(255, g + 10);
        d[i + 2] = Math.min(255, b + 40);
      }
    }
    ctx.putImageData(imgData, 0, 0);
  };

  /** Text font size in canvas pixels, shared by the on-screen layer and the saved image. */
  const captionFontSize = (canvasWidth: number) => Math.max(18, Math.round(canvasWidth / 24));
  const FONT_STACK = '-apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif';

  const drawSticker = (ctx: CanvasRenderingContext2D, w: number, h: number, s: TextSticker) => {
    const text = s.text.trim();
    if (!text) return;
    const fontSize = captionFontSize(w);
    ctx.font = `bold ${fontSize}px ${FONT_STACK}`;
    const textWidth = ctx.measureText(text).width;
    const pad = 14;
    const boxH = fontSize + 16;
    const cx = Math.round(s.x * w);
    const cy = Math.round(s.y * h);
    const x = Math.round(cx - textWidth / 2);
    ctx.fillStyle = 'rgba(0, 0, 0, 0.7)';
    ctx.beginPath();
    ctx.roundRect(x - pad, cy - boxH / 2, textWidth + pad * 2, boxH, 8);
    ctx.fill();
    ctx.fillStyle = s.color;
    ctx.textBaseline = 'middle';
    ctx.fillText(text, x, cy);
  };

  /** The image to save: the canvas plus every text layer, without touching the canvas. */
  const flattened = (canvas: HTMLCanvasElement): HTMLCanvasElement => {
    const layers = stickers().filter((s) => s.text.trim());
    if (layers.length === 0) return canvas;
    const out = document.createElement('canvas');
    out.width = canvas.width;
    out.height = canvas.height;
    const ctx = out.getContext('2d');
    if (!ctx) return canvas;
    ctx.drawImage(canvas, 0, 0);
    for (const s of layers) drawSticker(ctx, out.width, out.height, s);
    return out;
  };

  const selectedSticker = () => stickers().find((s) => s.id === selectedId()) ?? null;
  const updateSticker = (id: number, patch: Partial<TextSticker>) =>
    setStickers((list) => list.map((s) => (s.id === id ? { ...s, ...patch } : s)));
  const deleteSticker = (id: number) => {
    setStickers((list) => list.filter((s) => s.id !== id));
    if (selectedId() === id) setSelectedId(null);
  };
  /** Leaves the selected layer, dropping it if its text was cleared. */
  const deselectSticker = () => {
    const s = selectedSticker();
    if (s && !s.text.trim()) deleteSticker(s.id);
    setSelectedId(null);
  };
  const selectSticker = (id: number) => {
    if (selectedId() !== id) deselectSticker();
    setSelectedId(id);
  };
  const addSticker = () => {
    const text = draft().trim();
    if (!text) return;
    const id = ++stickerSeq;
    // New layers stack upward from the bottom so they don't land on each other.
    const y = Math.max(0.1, 0.85 - (stickers().length % 8) * 0.1);
    setStickers((list) => [...list, { id, text, x: 0.5, y, color: brushColor() }]);
    setSelectedId(id);
    setDraft('');
  };
  /** The input edits the selected layer's text, or the draft for a new one. */
  const inputText = () => selectedSticker()?.text ?? draft();
  const onTextInput = (value: string) => {
    const s = selectedSticker();
    if (s) updateSticker(s.id, { text: value });
    else setDraft(value);
  };
  /** Colors apply to the selected layer (and become the color for new layers). */
  const pickColor = (color: string) => {
    setBrushColor(color);
    const s = selectedSticker();
    if (photoTool() === 'text' && s) updateSticker(s.id, { color });
  };
  const activeColor = () =>
    photoTool() === 'text' ? (selectedSticker()?.color ?? brushColor()) : brushColor();

  const startStickerDrag = (e: PointerEvent, id: number) => {
    e.preventDefault();
    e.stopPropagation();
    selectSticker(id);
    const target = e.currentTarget as HTMLElement;
    try {
      target.setPointerCapture(e.pointerId);
    } catch {}
    const canvas = photoCanvasRef();
    // Read by id: the selection set just above may not be visible yet in this tick.
    const s = stickers().find((st) => st.id === id);
    if (!canvas || !s) return;
    const r = canvas.getBoundingClientRect();
    // Keep the grab offset so the layer doesn't jump to the pointer.
    const offX = (e.clientX - r.left) / r.width - s.x;
    const offY = (e.clientY - r.top) / r.height - s.y;
    const onMove = (ev: PointerEvent) =>
      updateSticker(id, {
        x: Math.max(0, Math.min(1, (ev.clientX - r.left) / r.width - offX)),
        y: Math.max(0, Math.min(1, (ev.clientY - r.top) / r.height - offY))
      });
    const onUp = () => {
      target.removeEventListener('pointermove', onMove);
      target.removeEventListener('pointerup', onUp);
      target.removeEventListener('pointercancel', onUp);
    };
    target.addEventListener('pointermove', onMove);
    target.addEventListener('pointerup', onUp);
    target.addEventListener('pointercancel', onUp);
  };

  /** Arrows move (Shift: farther), Delete removes, Enter or F2 edits the text. */
  const onStickerKey = (e: KeyboardEvent, id: number) => {
    const step = e.shiftKey ? 0.05 : 0.01;
    const delta: Record<string, [number, number]> = {
      ArrowLeft: [-step, 0],
      ArrowRight: [step, 0],
      ArrowUp: [0, -step],
      ArrowDown: [0, step]
    };
    const d = delta[e.key];
    if (d) {
      e.preventDefault();
      selectSticker(id);
      const s = stickers().find((st) => st.id === id);
      if (s)
        updateSticker(id, {
          x: Math.max(0, Math.min(1, s.x + d[0])),
          y: Math.max(0, Math.min(1, s.y + d[1]))
        });
    } else if (e.key === 'Delete' || e.key === 'Backspace') {
      e.preventDefault();
      deleteSticker(id);
    } else if (e.key === 'Enter' || e.key === 'F2') {
      e.preventDefault();
      selectSticker(id);
      textInputRef?.focus();
    } else if (e.key === 'Escape' && selectedId() === id) {
      e.stopPropagation();
      deselectSticker();
    }
  };

  onSettled(() => {
    requestAnimationFrame(() => {
      initPhotoCanvas(props.data.imageUrl, photoCanvasRef());
    });
    // Ctrl/Cmd+Z undoes, except while typing a caption.
    const onKey = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey) || e.key.toLowerCase() !== 'z' || e.shiftKey) return;
      const t = e.target as HTMLElement | null;
      if (t && (t.tagName === 'INPUT' || t.tagName === 'TEXTAREA')) return;
      e.preventDefault();
      undoPhoto();
    };
    document.addEventListener('keydown', onKey);
    return () => {
      document.removeEventListener('keydown', onKey);
      canvasObserver?.disconnect();
    };
  });

  const TOOLS = [
    { id: 'brush', label: 'Draw', icon: Paintbrush, hint: 'Draw on the photo' },
    { id: 'crop', label: 'Crop', icon: Crop, hint: 'Crop and rotate' },
    { id: 'text', label: 'Text', icon: Type, hint: 'Stamp a caption' },
    { id: 'filter', label: 'Filters', icon: Sparkles, hint: 'Color presets' }
  ] as const;
  const COLORS = [
    { value: '#ffffff', name: 'White' },
    { value: '#25d366', name: 'Green' },
    { value: '#ffd700', name: 'Yellow' },
    { value: '#ff9800', name: 'Orange' },
    { value: '#ff3b30', name: 'Red' },
    { value: '#00bcd4', name: 'Cyan' },
    { value: '#9c27b0', name: 'Purple' }
  ];
  const SIZES = [
    { value: 3, label: 'Fine', dot: 4 },
    { value: 7, label: 'Medium', dot: 8 },
    { value: 15, label: 'Bold', dot: 12 }
  ];
  const RATIOS = [
    { value: 'free', label: 'Free' },
    { value: '1:1', label: '1:1' },
    { value: '4:5', label: '4:5' },
    { value: '16:9', label: '16:9' }
  ] as const;
  const FILTERS = [
    { value: 'normal', label: 'Original' },
    { value: 'vivid', label: 'Vivid' },
    { value: 'bw', label: 'Mono' },
    { value: 'warm', label: 'Warm' },
    { value: 'cool', label: 'Cool' }
  ] as const;

  const LABEL = 'text-[11px] text-[#8696a0] font-medium';

  /** Color picker shared by Draw and Text: both paint with `brushColor`. */
  const colorSwatches = (label: string) => (
    <div role="group" aria-label={label} class="flex items-center gap-2">
      <span class={LABEL}>Color</span>
      <For each={COLORS}>
        {(c) => (
          <button
            type="button"
            aria-label={c.name}
            aria-pressed={activeColor() === c.value ? 'true' : 'false'}
            title={c.name}
            class={`w-6 h-6 p-0! rounded-full! border! border-black/30! cursor-pointer transition-transform outline-none focus-visible:ring-2 focus-visible:ring-accent/70 ${
              activeColor() === c.value
                ? 'ring-2 ring-white ring-offset-2 ring-offset-[#111b21]'
                : 'hover:scale-110'
            }`}
            style={{ background: c.value }}
            onClick={() => pickColor(c.value)}
          />
        )}
      </For>
    </div>
  );

  return (
    <div class="space-y-3.5">
      {/* Toolbar: tools on the left, history and resolution on the right */}
      <div class="flex items-center justify-between flex-wrap gap-2">
        <Segmented
          label="Editing tool"
          options={TOOLS.map((t) => ({ value: t.id, label: t.label, icon: t.icon, title: t.hint }))}
          value={photoTool()}
          onChange={(id) => {
            if (id !== 'text') deselectSticker();
            setPhotoTool(id);
          }}
        />

        <div class="flex items-center gap-1.5">
          <button
            type="button"
            class={ICON_BTN}
            aria-label="Undo"
            title="Undo (Ctrl+Z)"
            disabled={!canUndo()}
            onClick={undoPhoto}
          >
            <Undo2 size={14} />
          </button>
          <button
            type="button"
            class={ICON_BTN}
            aria-label="Reset to the original photo"
            title="Reset to the original photo"
            disabled={!canUndo()}
            onClick={() => resetPhoto()}
          >
            <RotateCcw size={14} />
          </button>
          <button
            type="button"
            aria-pressed={photoPreserveHd() ? 'true' : 'false'}
            disabled={!canHd()}
            class={`h-8 px-2.5 rounded-lg! text-[11px]! font-bold! flex items-center gap-1 cursor-pointer border! transition-colors outline-none focus-visible:ring-2 focus-visible:ring-accent/70 disabled:opacity-40 disabled:cursor-default ${toggleState(
              photoPreserveHd()
            )}`}
            title={
              !canHd()
                ? `This photo is ${SD_PHOTO_LONG_SIDE} px or smaller, so it is always sent in standard quality.`
                : photoPreserveHd()
                  ? `Sent in HD (up to ${HD_PHOTO_LONG_SIDE} px). Turn off for standard quality (${SD_PHOTO_LONG_SIDE} px); this resets edits.`
                  : `Standard quality (${SD_PHOTO_LONG_SIDE} px). Turn on to send in HD; this resets edits.`
            }
            onClick={() => {
              const next = !photoPreserveHd();
              setPhotoPreserveHd(next);
              resetPhoto(next);
            }}
          >
            <Show when={photoPreserveHd()}>
              <Check size={11} stroke-width={3} />
            </Show>
            <span>HD</span>
          </button>
        </div>
      </div>

      {/* Options for the selected tool */}
      <div class="min-h-11 bg-[#111b21] border border-[#2a3942] rounded-xl px-3 py-2 text-xs flex items-center">
        <Show when={photoTool() === 'brush'}>
          <div class="w-full flex items-center justify-between flex-wrap gap-x-4 gap-y-2">
            {colorSwatches('Brush color')}
            <div class="flex items-center gap-2">
              <span class={LABEL}>Size</span>
              <Segmented
                label="Brush size"
                options={SIZES.map((s) => ({
                  value: s.value,
                  label: (
                    <span class="flex items-center gap-1.5">
                      <span
                        aria-hidden="true"
                        class="rounded-full shrink-0"
                        style={{
                          width: `${s.dot}px`,
                          height: `${s.dot}px`,
                          background: brushColor()
                        }}
                      />
                      {s.label}
                    </span>
                  )
                }))}
                value={brushSize()}
                onChange={setBrushSize}
              />
            </div>
          </div>
        </Show>

        <Show when={photoTool() === 'crop'}>
          <div class="w-full flex items-center justify-between flex-wrap gap-x-4 gap-y-2">
            <div class="flex items-center gap-2">
              <span class={LABEL}>Aspect</span>
              <Segmented
                label="Crop aspect ratio"
                options={RATIOS}
                value={cropRatio()}
                onChange={snapCropRatio}
              />
            </div>
            <div class="flex items-center gap-1.5">
              <button type="button" class={GHOST_BTN} onClick={rotatePhoto90}>
                <RotateCw size={13} />
                <span>Rotate 90&deg;</span>
              </button>
              <button type="button" class={PRIMARY_BTN} onClick={applyCropNow}>
                <Check size={13} stroke-width={2.5} />
                <span>Apply crop</span>
              </button>
            </div>
          </div>
        </Show>

        <Show when={photoTool() === 'text'}>
          <div class="w-full flex items-center gap-x-4 gap-y-2 flex-wrap">
            <div class="flex-1 min-w-56 flex items-center gap-2">
              <input
                ref={textInputRef}
                type="text"
                aria-label={selectedSticker() ? 'Edit the selected text' : 'New text'}
                placeholder={selectedSticker() ? 'Text' : 'Type text, then Add'}
                class="flex-1 min-w-0 h-7 bg-[#182229] border border-[#2a3942] focus:border-[#00a884] rounded-md px-2.5 text-xs text-[#e9edef] outline-none"
                value={inputText()}
                onInput={(e) => onTextInput(e.currentTarget.value)}
                onKeyDown={(e) => {
                  if (e.key !== 'Enter') return;
                  if (selectedSticker()) deselectSticker();
                  else addSticker();
                }}
              />
              <Show
                when={selectedSticker()}
                fallback={
                  <button
                    type="button"
                    class={PRIMARY_BTN}
                    disabled={!draft().trim()}
                    onClick={addSticker}
                  >
                    Add text
                  </button>
                }
              >
                {(s) => (
                  <>
                    <button
                      type="button"
                      class={`${GHOST_BTN} hover:text-[#f15c6d]! hover:border-[#f15c6d]/40!`}
                      onClick={() => deleteSticker(s().id)}
                    >
                      <Trash2 size={13} />
                      <span>Delete</span>
                    </button>
                    <button type="button" class={PRIMARY_BTN} onClick={deselectSticker}>
                      Done
                    </button>
                  </>
                )}
              </Show>
            </div>
            {colorSwatches('Text color')}
          </div>
        </Show>

        <Show when={photoTool() === 'filter'}>
          <div class="flex items-center gap-2 flex-wrap">
            <span class={LABEL}>Preset</span>
            <Segmented
              label="Color preset"
              options={FILTERS}
              value={photoFilter()}
              onChange={applyPhotoFilter}
            />
            <span class="text-[11px] text-[#8696a0]">Presets start from the original photo.</span>
          </div>
        </Show>
      </div>

      {/* Interactive Canvas Surface */}
      <div
        class="relative border border-[#2a3942] rounded-xl overflow-hidden flex items-center justify-center p-2 min-h-[320px] max-h-[440px] select-none"
        style={{
          background: 'repeating-conic-gradient(#111b21 0% 25%, #182229 0% 50%) 50% / 20px 20px'
        }}
      >
        <div class="relative inline-block max-h-[420px] max-w-full">
          <canvas
            ref={(el) => {
              setPhotoCanvasRef(el);
              canvasObserver?.disconnect();
              canvasObserver = new ResizeObserver(([entry]) =>
                setDisplayW(entry.contentRect.width)
              );
              canvasObserver.observe(el);
              if (currentLoadedImg) {
                renderImageToCanvas(currentLoadedImg, el);
              } else {
                const data = props.data;
                if (data?.imageUrl) {
                  initPhotoCanvas(data.imageUrl, el);
                }
              }
            }}
            class={`max-h-[420px] max-w-full object-contain rounded shadow-2xl transition-all ${
              photoTool() === 'brush' ? 'cursor-crosshair' : 'cursor-default'
            }`}
            onPointerDown={(e) => {
              if (photoTool() === 'text') {
                // Clicking the photo outside a layer leaves the selected one.
                deselectSticker();
                return;
              }
              if (photoTool() !== 'brush') return;
              const canvas = photoCanvasRef();
              if (!canvas) return;
              const ctx = canvas.getContext('2d');
              if (!ctx) return;

              try {
                e.currentTarget.setPointerCapture(e.pointerId);
              } catch {}
              setIsDrawing(true);
              pushPhotoHistory();

              const rect = canvas.getBoundingClientRect();
              const scaleX = canvas.width / rect.width;
              const scaleY = canvas.height / rect.height;
              const x = (e.clientX - rect.left) * scaleX;
              const y = (e.clientY - rect.top) * scaleY;

              ctx.beginPath();
              ctx.fillStyle = brushColor();
              ctx.arc(x, y, brushSize() / 2, 0, Math.PI * 2);
              ctx.fill();

              ctx.beginPath();
              ctx.moveTo(x, y);
              ctx.strokeStyle = brushColor();
              ctx.lineWidth = brushSize();
              ctx.lineCap = 'round';
              ctx.lineJoin = 'round';
            }}
            onPointerMove={(e) => {
              if (!isDrawing() || photoTool() !== 'brush') return;
              const canvas = photoCanvasRef();
              if (!canvas) return;
              const ctx = canvas.getContext('2d');
              if (!ctx) return;

              const rect = canvas.getBoundingClientRect();
              const scaleX = canvas.width / rect.width;
              const scaleY = canvas.height / rect.height;
              const x = (e.clientX - rect.left) * scaleX;
              const y = (e.clientY - rect.top) * scaleY;

              ctx.lineTo(x, y);
              ctx.stroke();
            }}
            onPointerUp={(e) => {
              if (isDrawing()) {
                setIsDrawing(false);
                try {
                  e.currentTarget.releasePointerCapture(e.pointerId);
                } catch {}
              }
            }}
            onPointerCancel={() => setIsDrawing(false)}
          />

          {/* Text layers: select, drag, re-type or delete them until the photo is saved */}
          <Show when={dims()}>
            {(d) => {
              const scale = () => (displayW() || d().w) / d().w;
              const font = () => captionFontSize(d().w) * scale();
              const editable = () => photoTool() === 'text';
              return (
                // Keyed by id: moving or re-typing a layer updates its element instead of
                // replacing it, so a drag keeps its pointer capture.
                <For each={stickers()} keyed={(st) => st.id}>
                  {(s) => {
                    const id = s().id;
                    const selected = () => editable() && selectedId() === id;
                    return (
                      <div
                        role="button"
                        tabindex={editable() ? 0 : -1}
                        aria-label={`Text "${s().text}". Drag or use the arrow keys to move; Enter edits, Delete removes.`}
                        aria-pressed={selected() ? 'true' : 'false'}
                        class={`absolute whitespace-nowrap font-bold leading-none touch-none select-none outline-none ${
                          editable()
                            ? 'cursor-move focus-visible:ring-2 focus-visible:ring-accent'
                            : 'pointer-events-none'
                        } ${selected() ? 'ring-2 ring-dashed ring-white/80' : ''}`}
                        style={{
                          left: `${s().x * 100}%`,
                          top: `${s().y * 100}%`,
                          transform: 'translate(-50%, -50%)',
                          color: s().color,
                          background: 'rgba(0, 0, 0, 0.7)',
                          'font-size': `${font()}px`,
                          padding: `${8 * scale()}px ${14 * scale()}px`,
                          'border-radius': `${8 * scale()}px`,
                          'font-family': FONT_STACK
                        }}
                        onPointerDown={(e) => editable() && startStickerDrag(e, id)}
                        onDblClick={() => {
                          if (!editable()) return;
                          selectSticker(id);
                          textInputRef?.focus();
                        }}
                        onKeyDown={(e) => onStickerKey(e, id)}
                      >
                        {s().text.trim() || ' '}
                        <Show when={selected()}>
                          <button
                            type="button"
                            aria-label="Delete this text"
                            title="Delete"
                            class="absolute -top-2.5 -right-2.5 w-5 h-5 p-0! rounded-full! flex items-center justify-center border-none! bg-[#f15c6d]! text-white! cursor-pointer shadow"
                            onPointerDown={(e) => e.stopPropagation()}
                            onClick={(e) => {
                              e.stopPropagation();
                              deleteSticker(id);
                            }}
                          >
                            <X size={11} stroke-width={3} />
                          </button>
                        </Show>
                      </div>
                    );
                  }}
                </For>
              );
            }}
          </Show>
          {/* Interactive Crop Resizer Overlay */}
          <Show when={photoTool() === 'crop'}>
            <div class="absolute inset-0 pointer-events-auto select-none overflow-hidden rounded">
              {/* 4 Dimmed Masks */}
              <div
                class="absolute left-0 right-0 top-0 bg-black/60 pointer-events-none"
                style={{ height: `${cropBox().y}%` }}
              />
              <div
                class="absolute left-0 right-0 bottom-0 bg-black/60 pointer-events-none"
                style={{ height: `${100 - (cropBox().y + cropBox().h)}%` }}
              />
              <div
                class="absolute left-0 bg-black/60 pointer-events-none"
                style={{
                  top: `${cropBox().y}%`,
                  height: `${cropBox().h}%`,
                  width: `${cropBox().x}%`
                }}
              />
              <div
                class="absolute right-0 bg-black/60 pointer-events-none"
                style={{
                  top: `${cropBox().y}%`,
                  height: `${cropBox().h}%`,
                  width: `${100 - (cropBox().x + cropBox().w)}%`
                }}
              />

              {/* Crop Box with Rule-of-Thirds Grid & Handles */}
              <div
                class="absolute border border-white shadow-[0_0_0_1px_rgba(0,0,0,0.5)] cursor-move"
                style={{
                  left: `${cropBox().x}%`,
                  top: `${cropBox().y}%`,
                  width: `${cropBox().w}%`,
                  height: `${cropBox().h}%`
                }}
                onPointerDown={(e) => {
                  e.stopPropagation();
                  const target = e.currentTarget as HTMLElement;
                  try {
                    target.setPointerCapture(e.pointerId);
                  } catch {}
                  const parent = target.parentElement;
                  if (!parent) return;
                  const rect = parent.getBoundingClientRect();
                  const startX = e.clientX;
                  const startY = e.clientY;
                  const initialBox = { ...cropBox() };

                  const onMove = (ev: PointerEvent) => {
                    const dx = ((ev.clientX - startX) / rect.width) * 100;
                    const dy = ((ev.clientY - startY) / rect.height) * 100;
                    const newX = Math.max(0, Math.min(100 - initialBox.w, initialBox.x + dx));
                    const newY = Math.max(0, Math.min(100 - initialBox.h, initialBox.y + dy));
                    setCropBox({ ...initialBox, x: newX, y: newY });
                  };

                  const onUp = (ev: PointerEvent) => {
                    try {
                      target.releasePointerCapture(ev.pointerId);
                    } catch {}
                    window.removeEventListener('pointermove', onMove as any);
                    window.removeEventListener('pointerup', onUp as any);
                  };
                  window.addEventListener('pointermove', onMove as any);
                  window.addEventListener('pointerup', onUp as any);
                }}
              >
                {/* 3x3 Grid Lines */}
                <div class="absolute inset-0 grid grid-cols-3 grid-rows-3 pointer-events-none">
                  <div class="border-r border-b border-white/30" />
                  <div class="border-r border-b border-white/30" />
                  <div class="border-b border-white/30" />
                  <div class="border-r border-b border-white/30" />
                  <div class="border-r border-b border-white/30" />
                  <div class="border-b border-white/30" />
                  <div class="border-r border-b border-white/30" />
                  <div class="border-r border-b border-white/30" />
                  <div />
                </div>

                {/* Corner Handles */}
                <div
                  class="absolute -top-1.5 -left-1.5 w-4 h-4 border-t-2 border-l-2 border-white cursor-nw-resize z-20"
                  onPointerDown={(e) => handleCornerResize(e, 'tl')}
                  title="Resize crop"
                />
                <div
                  class="absolute -top-1.5 -right-1.5 w-4 h-4 border-t-2 border-r-2 border-white cursor-ne-resize z-20"
                  onPointerDown={(e) => handleCornerResize(e, 'tr')}
                  title="Resize crop"
                />
                <div
                  class="absolute -bottom-1.5 -left-1.5 w-4 h-4 border-b-2 border-l-2 border-white cursor-sw-resize z-20"
                  onPointerDown={(e) => handleCornerResize(e, 'bl')}
                  title="Resize crop"
                />
                <div
                  class="absolute -bottom-1.5 -right-1.5 w-4 h-4 border-b-2 border-r-2 border-white cursor-se-resize z-20"
                  onPointerDown={(e) => handleCornerResize(e, 'br')}
                  title="Resize crop"
                />
              </div>
            </div>
          </Show>
        </div>
      </div>

      {/* Footer Controls */}
      <div class="flex items-center justify-between gap-2.5 pt-3 border-t border-[#222d34]">
        <span class="text-[11px] text-[#8696a0] tabular-nums">
          <Show when={dims()}>
            {(d) => (
              <>
                {`${d().w} × ${d().h} px · `}
                <span class={isHdPhoto(d().w, d().h) ? 'text-[#00a884] font-semibold' : ''}>
                  {isHdPhoto(d().w, d().h) ? 'HD' : 'Standard quality'}
                </span>
              </>
            )}
          </Show>
        </span>
        <div class="flex items-center gap-2.5">
          <button
            type="button"
            class="btn-cancel h-8 px-3.5 text-xs font-medium rounded-lg cursor-pointer"
            onClick={props.onClose}
          >
            Cancel
          </button>
          <button
            type="button"
            class="btn-accent h-8 px-4 text-xs font-medium rounded-lg flex items-center gap-1.5 cursor-pointer shadow-sm disabled:opacity-50"
            disabled={isSavingPhoto()}
            onClick={async () => {
              const canvas = photoCanvasRef();
              if (!canvas) return;
              setIsSavingPhoto(true);
              try {
                // Text layers are drawn into the saved copy only.
                const out = flattened(canvas);
                const quality = photoPreserveHd() ? 0.96 : 0.88;
                const dataUrl = out.toDataURL('image/jpeg', quality);
                const modalInfo = props.data;
                if (modalInfo?.campaignId) {
                  const ok = await saveEditedPhoto(
                    modalInfo.campaignId,
                    modalInfo.fileName || '',
                    dataUrl
                  );
                  if (ok) setActiveModal(null);
                } else if (modalInfo?.onSave) {
                  let thumbB64: string | undefined;
                  try {
                    const thumbCanvas = document.createElement('canvas');
                    thumbCanvas.width = 120;
                    thumbCanvas.height = 120;
                    const thumbCtx = thumbCanvas.getContext('2d');
                    thumbCtx?.drawImage(out, 0, 0, 120, 120);
                    thumbB64 = thumbCanvas.toDataURL('image/jpeg', 0.8).split(',')[1];
                  } catch {}
                  await modalInfo.onSave(dataUrl, thumbB64 || '');
                  if (activeModal()?.type === 'edit_photo') {
                    if (modalInfo.returnToDirectMessage) {
                      setActiveModal({
                        type: 'direct_message',
                        preserveState: true
                      });
                    } else if (modalInfo.returnToCreateCampaign) {
                      setActiveModal({
                        type: 'create_campaign',
                        preserveState: true
                      });
                    } else {
                      setActiveModal(null);
                    }
                  }
                } else {
                  setActiveModal(null);
                }
              } finally {
                setIsSavingPhoto(false);
              }
            }}
          >
            <Check size={14} />
            <span>{isSavingPhoto() ? 'Saving photo…' : 'Save photo'}</span>
          </button>
        </div>
      </div>
    </div>
  );
}
