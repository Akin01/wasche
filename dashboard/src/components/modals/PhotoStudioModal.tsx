import { createSignal, onSettled, Show, For } from 'solid-js';
import { showToast, setActiveModal, saveEditedPhoto, activeModal } from '../store';
import { Paintbrush, Crop, Sparkles, Type, Undo2, RotateCw, RotateCcw, Check } from '../../icons';
import {
  GHOST_BTN,
  ICON_BTN,
  PRIMARY_BTN,
  SEG_BTN as SEG,
  SEG_GROUP as GROUP,
  segState,
  toggleState
} from './shared';

export interface TextSticker {
  text: string;
  x: number;
  y: number;
  color: string;
  fontSize: number;
  align: 'left' | 'center' | 'right';
  hasBg: boolean;
  isDragging?: boolean;
}

export default function PhotoStudioModal(props: {
  data: {
    imageUrl: string;
    onSave?: (b64: string, blobUrl: string) => void;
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
  const [textCaption, setTextCaption] = createSignal('');
  /** Caption center as fractions of the canvas; dragged on the photo before stamping. */
  const [textPos, setTextPos] = createSignal({ x: 0.5, y: 0.88 });
  /** On-screen width of the canvas, to size the caption preview like the stamped text. */
  const [displayW, setDisplayW] = createSignal(0);
  let canvasObserver: ResizeObserver | undefined;
  const [isSavingPhoto, setIsSavingPhoto] = createSignal(false);
  const [photoPreserveHd, setPhotoPreserveHd] = createSignal(true);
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

  const renderImageToCanvas = (img: HTMLImageElement, canvasEl?: HTMLCanvasElement | null) => {
    const canvas = canvasEl || photoCanvasRef();
    if (!canvas || !img) return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;

    let w = img.naturalWidth || img.width || 800;
    let h = img.naturalHeight || img.height || 600;
    const maxDim = photoPreserveHd() ? 4096 : 800;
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

  const resetPhoto = () => {
    const img = photoOriginalImg() || currentLoadedImg;
    const canvas = photoCanvasRef();
    if (!img || !canvas) return;
    renderImageToCanvas(img, canvas);
    setPhotoFilter('normal');
    setCropRatio('free');
  };

  const initPhotoCanvas = (imageUrl: string, canvasEl?: HTMLCanvasElement | null) => {
    const img = new window.Image();
    img.crossOrigin = 'anonymous';
    img.onload = () => {
      currentLoadedImg = img;
      setPhotoOriginalImg(img);
      renderImageToCanvas(img, canvasEl);
    };
    img.onerror = () => {
      const fallbackImg = new window.Image();
      fallbackImg.onload = () => {
        currentLoadedImg = fallbackImg;
        setPhotoOriginalImg(fallbackImg);
        renderImageToCanvas(fallbackImg, canvasEl);
      };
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

    let targetRatio = 1;
    if (ratio === '1:1') targetRatio = 1;
    else if (ratio === '4:5') targetRatio = 4 / 5;
    else if (ratio === '16:9') targetRatio = 16 / 9;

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

    const boxX = Math.round((100 - boxW) / 2);
    const boxY = Math.round((100 - boxH) / 2);
    setCropBox({
      x: Math.max(2, boxX),
      y: Math.max(2, boxY),
      w: Math.min(96, Math.round(boxW)),
      h: Math.min(96, Math.round(boxH))
    });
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
    showToast('Crop applied', 'success');
  };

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

    const onMove = (ev: PointerEvent) => {
      const dx = ((ev.clientX - startX) / rect.width) * 100;
      const dy = ((ev.clientY - startY) / rect.height) * 100;
      let { x, y, w, h } = init;

      if (corner === 'br') {
        w = Math.max(10, Math.min(100 - x, init.w + dx));
        h = Math.max(10, Math.min(100 - y, init.h + dy));
      } else if (corner === 'bl') {
        const nextX = Math.max(0, Math.min(init.x + init.w - 10, init.x + dx));
        w = init.w + (init.x - nextX);
        x = nextX;
        h = Math.max(10, Math.min(100 - y, init.h + dy));
      } else if (corner === 'tr') {
        const nextY = Math.max(0, Math.min(init.y + init.h - 10, init.y + dy));
        h = init.h + (init.y - nextY);
        y = nextY;
        w = Math.max(10, Math.min(100 - x, init.w + dx));
      } else if (corner === 'tl') {
        const nextX = Math.max(0, Math.min(init.x + init.w - 10, init.x + dx));
        const nextY = Math.max(0, Math.min(init.y + init.h - 10, init.y + dy));
        w = init.w + (init.x - nextX);
        h = init.h + (init.y - nextY);
        x = nextX;
        y = nextY;
      }

      setCropBox({ x, y, w, h });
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

  /** Caption font size in canvas pixels, shared by the preview and the stamp. */
  const captionFontSize = (canvasWidth: number) => Math.max(18, Math.round(canvasWidth / 24));

  const stampText = () => {
    const text = textCaption().trim();
    if (!text) return;
    const canvas = photoCanvasRef();
    if (!canvas) return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;

    pushPhotoHistory();
    const fontSize = captionFontSize(canvas.width);
    ctx.font = `bold ${fontSize}px -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif`;
    const textWidth = ctx.measureText(text).width;
    const pad = 14;
    const boxH = fontSize + 16;
    const { x: fx, y: fy } = textPos();
    const cx = Math.round(fx * canvas.width);
    const cy = Math.round(fy * canvas.height);
    const x = Math.round(cx - textWidth / 2);

    // Semi-transparent pill backdrop
    ctx.fillStyle = 'rgba(0, 0, 0, 0.7)';
    ctx.beginPath();
    ctx.roundRect(x - pad, cy - boxH / 2, textWidth + pad * 2, boxH, 8);
    ctx.fill();

    // Text with chosen color
    ctx.fillStyle = brushColor();
    ctx.textBaseline = 'middle';
    ctx.fillText(text, x, cy);
    setTextCaption('');
    showToast('Caption stamped onto photo', 'info');
  };

  /** Moves the caption preview so its center sits under the pointer. */
  const placeCaptionAt = (clientX: number, clientY: number) => {
    const canvas = photoCanvasRef();
    if (!canvas) return;
    const r = canvas.getBoundingClientRect();
    setTextPos({
      x: Math.max(0, Math.min(1, (clientX - r.left) / r.width)),
      y: Math.max(0, Math.min(1, (clientY - r.top) / r.height))
    });
  };

  const startCaptionDrag = (e: PointerEvent) => {
    e.preventDefault();
    e.stopPropagation();
    const target = e.currentTarget as HTMLElement;
    try {
      target.setPointerCapture(e.pointerId);
    } catch {}
    const canvas = photoCanvasRef();
    if (!canvas) return;
    const r = canvas.getBoundingClientRect();
    // Keep the grab offset so the caption doesn't jump to the pointer.
    const start = textPos();
    const offX = (e.clientX - r.left) / r.width - start.x;
    const offY = (e.clientY - r.top) / r.height - start.y;
    const onMove = (ev: PointerEvent) =>
      setTextPos({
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

  const nudgeCaption = (e: KeyboardEvent) => {
    const step = e.shiftKey ? 0.05 : 0.01;
    const delta: Record<string, [number, number]> = {
      ArrowLeft: [-step, 0],
      ArrowRight: [step, 0],
      ArrowUp: [0, -step],
      ArrowDown: [0, step]
    };
    const d = delta[e.key];
    if (!d) {
      if (e.key === 'Enter') stampText();
      return;
    }
    e.preventDefault();
    const p = textPos();
    setTextPos({
      x: Math.max(0, Math.min(1, p.x + d[0])),
      y: Math.max(0, Math.min(1, p.y + d[1]))
    });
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
            aria-pressed={brushColor() === c.value ? 'true' : 'false'}
            title={c.name}
            class={`w-6 h-6 p-0! rounded-full! border! border-black/30! cursor-pointer transition-transform outline-none focus-visible:ring-2 focus-visible:ring-accent/70 ${
              brushColor() === c.value
                ? 'ring-2 ring-white ring-offset-2 ring-offset-[#111b21]'
                : 'hover:scale-110'
            }`}
            style={{ background: c.value }}
            onClick={() => setBrushColor(c.value)}
          />
        )}
      </For>
    </div>
  );

  return (
    <div class="space-y-3.5">
      {/* Toolbar: tools on the left, history and resolution on the right */}
      <div class="flex items-center justify-between flex-wrap gap-2">
        <div role="group" aria-label="Editing tool" class={GROUP}>
          <For each={TOOLS}>
            {(tool) => (
              <button
                type="button"
                aria-pressed={photoTool() === tool.id ? 'true' : 'false'}
                title={tool.hint}
                class={`${SEG} ${segState(photoTool() === tool.id)}`}
                onClick={() => setPhotoTool(tool.id)}
              >
                <tool.icon size={13} />
                <span>{tool.label}</span>
              </button>
            )}
          </For>
        </div>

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
            onClick={resetPhoto}
          >
            <RotateCcw size={14} />
          </button>
          <button
            type="button"
            aria-pressed={photoPreserveHd() ? 'true' : 'false'}
            class={`h-8 px-2.5 rounded-lg! text-[11px]! font-bold! flex items-center gap-1 cursor-pointer border! transition-colors outline-none focus-visible:ring-2 focus-visible:ring-accent/70 ${toggleState(
              photoPreserveHd()
            )}`}
            title={
              photoPreserveHd()
                ? 'Full resolution (up to 4096 px). Click for standard 800 px; this resets edits.'
                : 'Standard resolution (800 px). Click for full resolution; this resets edits.'
            }
            onClick={() => {
              setPhotoPreserveHd(!photoPreserveHd());
              resetPhoto();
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
              <div role="group" aria-label="Brush size" class={GROUP}>
                <For each={SIZES}>
                  {(s) => (
                    <button
                      type="button"
                      aria-pressed={brushSize() === s.value ? 'true' : 'false'}
                      class={`${SEG} ${segState(brushSize() === s.value)}`}
                      onClick={() => setBrushSize(s.value)}
                    >
                      <span
                        aria-hidden="true"
                        class="rounded-full shrink-0"
                        style={{
                          width: `${s.dot}px`,
                          height: `${s.dot}px`,
                          background: brushColor()
                        }}
                      />
                      <span>{s.label}</span>
                    </button>
                  )}
                </For>
              </div>
            </div>
          </div>
        </Show>

        <Show when={photoTool() === 'crop'}>
          <div class="w-full flex items-center justify-between flex-wrap gap-x-4 gap-y-2">
            <div class="flex items-center gap-2">
              <span class={LABEL}>Aspect</span>
              <div role="group" aria-label="Crop aspect ratio" class={GROUP}>
                <For each={RATIOS}>
                  {(r) => (
                    <button
                      type="button"
                      aria-pressed={cropRatio() === r.value ? 'true' : 'false'}
                      class={`${SEG} ${segState(cropRatio() === r.value)}`}
                      onClick={() => snapCropRatio(r.value)}
                    >
                      {r.label}
                    </button>
                  )}
                </For>
              </div>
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
                type="text"
                aria-label="Caption text"
                placeholder="Type a caption, then drag it on the photo"
                class="flex-1 min-w-0 h-7 bg-[#182229] border border-[#2a3942] focus:border-[#00a884] rounded-md px-2.5 text-xs text-[#e9edef] outline-none"
                value={textCaption()}
                onInput={(e) => setTextCaption(e.currentTarget.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter') stampText();
                }}
              />
              <button
                type="button"
                class={PRIMARY_BTN}
                disabled={!textCaption().trim()}
                onClick={stampText}
              >
                Stamp
              </button>
            </div>
            {colorSwatches('Text color')}
          </div>
        </Show>

        <Show when={photoTool() === 'filter'}>
          <div class="flex items-center gap-2 flex-wrap">
            <span class={LABEL}>Preset</span>
            <div role="group" aria-label="Color preset" class={GROUP}>
              <For each={FILTERS}>
                {(f) => (
                  <button
                    type="button"
                    aria-pressed={photoFilter() === f.value ? 'true' : 'false'}
                    class={`${SEG} ${segState(photoFilter() === f.value)}`}
                    onClick={() => applyPhotoFilter(f.value)}
                  >
                    {f.label}
                  </button>
                )}
              </For>
            </div>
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
              photoTool() === 'brush' || (photoTool() === 'text' && textCaption().trim())
                ? 'cursor-crosshair'
                : 'cursor-default'
            }`}
            onPointerDown={(e) => {
              if (photoTool() === 'text') {
                if (textCaption().trim()) placeCaptionAt(e.clientX, e.clientY);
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

          {/* Caption preview: drag (or click the photo, or use arrow keys) to place it, then Stamp */}
          <Show when={photoTool() === 'text' && textCaption().trim() !== '' ? dims() : null}>
            {(d) => {
              const scale = () => (displayW() || d().w) / d().w;
              const font = () => captionFontSize(d().w) * scale();
              return (
                <div
                  role="button"
                  tabindex="0"
                  aria-label="Caption position. Drag, or use the arrow keys; Enter stamps it."
                  class="absolute whitespace-nowrap font-bold leading-none cursor-move touch-none select-none outline-none ring-1 ring-dashed ring-white/60 focus-visible:ring-2 focus-visible:ring-accent"
                  style={{
                    left: `${textPos().x * 100}%`,
                    top: `${textPos().y * 100}%`,
                    transform: 'translate(-50%, -50%)',
                    color: brushColor(),
                    background: 'rgba(0, 0, 0, 0.7)',
                    'font-size': `${font()}px`,
                    padding: `${8 * scale()}px ${14 * scale()}px`,
                    'border-radius': `${8 * scale()}px`,
                    'font-family':
                      '-apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif'
                  }}
                  onPointerDown={startCaptionDrag}
                  onKeyDown={nudgeCaption}
                >
                  {textCaption().trim()}
                </div>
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
                  title="Resize Crop Box"
                />
                <div
                  class="absolute -top-1.5 -right-1.5 w-4 h-4 border-t-2 border-r-2 border-white cursor-ne-resize z-20"
                  onPointerDown={(e) => handleCornerResize(e, 'tr')}
                  title="Resize Crop Box"
                />
                <div
                  class="absolute -bottom-1.5 -left-1.5 w-4 h-4 border-b-2 border-l-2 border-white cursor-sw-resize z-20"
                  onPointerDown={(e) => handleCornerResize(e, 'bl')}
                  title="Resize Crop Box"
                />
                <div
                  class="absolute -bottom-1.5 -right-1.5 w-4 h-4 border-b-2 border-r-2 border-white cursor-se-resize z-20"
                  onPointerDown={(e) => handleCornerResize(e, 'br')}
                  title="Resize Crop Box"
                />
              </div>
            </div>
          </Show>
        </div>
      </div>

      {/* Footer Controls */}
      <div class="flex items-center justify-between gap-2.5 pt-3 border-t border-[#222d34]">
        <span class="text-[11px] text-[#8696a0] tabular-nums">
          <Show when={dims()}>{(d) => `${d().w} × ${d().h} px`}</Show>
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
                // A caption still being placed is part of the photo the user sees.
                if (textCaption().trim()) stampText();
                const quality = photoPreserveHd() ? 0.96 : 0.88;
                const dataUrl = canvas.toDataURL('image/jpeg', quality);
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
                    thumbCtx?.drawImage(canvas, 0, 0, 120, 120);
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
            <span>{isSavingPhoto() ? 'Saving Photo...' : 'Apply & Save Photo'}</span>
          </button>
        </div>
      </div>
    </div>
  );
}
