import { createSignal, onSettled } from 'solid-js';

export interface ResizablePanelOptions {
  /** localStorage keys for the width (px) and the collapsed flag ('1' / '0'). */
  widthKey: string;
  collapsedKey: string;
  min: number;
  max: number;
  initial: number;
  /** The content beside the panel keeps at least this much room when the panel grows. */
  contentMin: number;
  /** Media query of the side-by-side layout, where the panel resizes and collapses to a rail. */
  wideQuery: string;
}

/** Rail width (`w-11`) plus the 16 px gap the resize handle leaves when expanded. */
const RAIL_SLOT = 44 + 16;
/** Collapse and expand slide the panel slot's width; both layers stay mounted meanwhile. */
const ANIM_MS = 280;

const readStored = (key: string) => {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
};
const store = (key: string, value: string) => {
  try {
    localStorage.setItem(key, value);
  } catch {}
};

export interface ResizablePanel {
  min: number;
  /** Current maximum width, after leaving `contentMin` for the content. */
  max: () => number;
  /** Panel width, clamped to the room available. */
  width: () => number;
  /** Width of the slot holding rail and panel: the rail, or the panel plus the handle. */
  slotWidth: () => number;
  collapsed: () => boolean;
  setCollapsed: (collapsed: boolean) => void;
  /** True while the slot animates between rail and panel; both layers render meanwhile. */
  animating: () => boolean;
  resizing: () => boolean;
  /** True in the side-by-side layout (`wideQuery`). */
  wide: () => boolean;
  startResize: (e: PointerEvent) => void;
  onResizeKey: (e: KeyboardEvent) => void;
  containerRef: (el: HTMLElement) => void;
  panelRef: (el: HTMLElement) => void;
  railToggleRef: (el: HTMLElement) => void;
}

/**
 * A side panel beside the page content: drag or arrow-key resizable, collapsible to a rail, with
 * width and collapsed state persisted across reloads. Markup stays with the page; bind
 * `containerRef` to the element holding panel and content, `panelRef` / `railToggleRef` to the
 * panel and the rail's expand button, render `PanelResizeHandle` beside the panel, and mark the
 * panel's collapse button with `data-panel-collapse` so focus returns to it on expand.
 */
export function createResizablePanel(opts: ResizablePanelOptions): ResizablePanel {
  let container: HTMLElement | undefined;
  let panel: HTMLElement | undefined;
  let railToggle: HTMLElement | undefined;

  const wideMedia = window.matchMedia(opts.wideQuery);
  const [wide, setWide] = createSignal(wideMedia.matches);
  onSettled(() => {
    const onMedia = (e: MediaQueryListEvent) => setWide(e.matches);
    wideMedia.addEventListener('change', onMedia);
    // The query may have flipped between creation and now.
    setWide(wideMedia.matches);
    return () => wideMedia.removeEventListener('change', onMedia);
  });

  // Container width, tracked so the panel never squeezes the content when the window narrows.
  const [containerWidth, setContainerWidth] = createSignal(0);
  onSettled(() => {
    if (!container) return;
    const observer = new ResizeObserver(([entry]) => setContainerWidth(entry.contentRect.width));
    observer.observe(container);
    return () => observer.disconnect();
  });
  const max = () =>
    containerWidth() > 0
      ? Math.max(opts.min, Math.min(opts.max, containerWidth() - opts.contentMin))
      : opts.max;
  const clamp = (w: number) => Math.round(Math.min(max(), Math.max(opts.min, w)));

  const [rawWidth, setRawWidth] = createSignal(
    Math.min(opts.max, Math.max(opts.min, Number(readStored(opts.widthKey)) || opts.initial))
  );
  const width = () => clamp(rawWidth());
  const commitWidth = (w: number) => {
    const next = clamp(w);
    setRawWidth(next);
    store(opts.widthKey, String(next));
  };

  const [collapsed, setCollapsedRaw] = createSignal(readStored(opts.collapsedKey) === '1');
  const [resizing, setResizing] = createSignal(false);
  const [animating, setAnimating] = createSignal(false);
  let animTimer: number | undefined;
  onSettled(() => () => clearTimeout(animTimer));

  const setCollapsed = (next: boolean) => {
    if (next === collapsed()) return;
    // Focus follows the toggle into the layer being shown, since the other one turns inert.
    const hadFocus = (next ? panel : railToggle)?.contains(document.activeElement);
    if (wide() && !window.matchMedia('(prefers-reduced-motion: reduce)').matches) {
      setAnimating(true);
      clearTimeout(animTimer);
      animTimer = window.setTimeout(() => setAnimating(false), ANIM_MS);
    }
    setCollapsedRaw(next);
    store(opts.collapsedKey, next ? '1' : '0');
    if (hadFocus) {
      requestAnimationFrame(() =>
        (next ? railToggle : panel?.querySelector<HTMLElement>('[data-panel-collapse]'))?.focus()
      );
    }
  };

  let stopResize: (() => void) | undefined;
  onSettled(() => () => stopResize?.());
  /** Last press on the handle; a second press within 400 ms resets the width. */
  let lastPress = { at: 0, x: 0 };
  const startResize = (e: PointerEvent) => {
    if (e.button !== 0) return;
    // preventDefault stops text selection while dragging, but also stops the browser from
    // counting clicks (no `dblclick`, `detail` stays 1), so double presses are detected here.
    e.preventDefault();
    const now = performance.now();
    if (now - lastPress.at < 400 && Math.abs(e.clientX - lastPress.x) < 4) {
      lastPress = { at: 0, x: 0 };
      commitWidth(opts.initial);
      return;
    }
    lastPress = { at: now, x: e.clientX };
    const handle = e.currentTarget as HTMLElement;
    handle.setPointerCapture(e.pointerId);
    const startX = e.clientX;
    const startWidth = rawWidth();
    let latest = startWidth;
    setResizing(true);
    const { cursor, userSelect } = document.body.style;
    document.body.style.cursor = 'col-resize';
    document.body.style.userSelect = 'none';
    const move = (ev: PointerEvent) => {
      latest = startWidth + ev.clientX - startX;
      setRawWidth(clamp(latest));
    };
    // eslint-disable-next-line solid/reactivity -- a pointer event listener, added below
    stopResize = () => {
      handle.removeEventListener('pointermove', move);
      handle.removeEventListener('pointerup', stopResize!);
      handle.removeEventListener('pointercancel', stopResize!);
      document.body.style.cursor = cursor;
      document.body.style.userSelect = userSelect;
      setResizing(false);
      stopResize = undefined;
      // Dragging well past the minimum collapses the panel, like a sidebar.
      if (latest < opts.min - 60) {
        setRawWidth(startWidth);
        setCollapsed(true);
      } else {
        commitWidth(latest);
      }
    };
    handle.addEventListener('pointermove', move);
    handle.addEventListener('pointerup', stopResize);
    handle.addEventListener('pointercancel', stopResize);
  };

  const onResizeKey = (e: KeyboardEvent) => {
    const step = e.shiftKey ? 48 : 16;
    const actions: Record<string, () => void> = {
      ArrowLeft: () => commitWidth(rawWidth() - step),
      ArrowRight: () => commitWidth(rawWidth() + step),
      Home: () => commitWidth(opts.min),
      End: () => commitWidth(max()),
      Enter: () => setCollapsed(true)
    };
    const action = actions[e.key];
    if (!action) return;
    e.preventDefault();
    action();
  };

  return {
    min: opts.min,
    max,
    width,
    slotWidth: () => (collapsed() ? RAIL_SLOT : width() + 16),
    collapsed,
    setCollapsed,
    animating,
    resizing,
    wide,
    startResize,
    onResizeKey,
    containerRef: (el) => (container = el),
    panelRef: (el) => (panel = el),
    railToggleRef: (el) => (railToggle = el)
  };
}
