import type { ResizablePanel } from './resizablePanel';

/**
 * The separator beside a resizable side panel: drag it, double-click to reset, or focus it and use
 * the arrow keys (Shift for bigger steps), Home, End, and Enter to collapse. A short grip marks it
 * at rest and a full-height line on hover, both at least 3:1 against the page.
 */
export default function PanelResizeHandle(props: {
  panel: ResizablePanel;
  label: string;
  /** Id of the panel it resizes. */
  controls: string;
  /** Display classes, e.g. `hidden lg:flex`: the handle only exists in the side-by-side layout. */
  class: string;
}) {
  return (
    <div
      role="separator"
      tabindex="0"
      aria-orientation="vertical"
      aria-label={props.label}
      aria-controls={props.controls}
      aria-valuemin={props.panel.min}
      aria-valuemax={props.panel.max()}
      aria-valuenow={props.panel.width()}
      title="Drag to resize, double-click to reset"
      class={[
        'group/handle relative w-4 shrink-0 self-stretch justify-center cursor-col-resize outline-none touch-none',
        props.class
      ]}
      onPointerDown={(e) => props.panel.startResize(e)}
      onKeyDown={(e) => props.panel.onResizeKey(e)}
    >
      <span
        aria-hidden="true"
        class={[
          'absolute top-1/2 left-1/2 -translate-x-1/2 -translate-y-1/2 w-1 h-8 rounded-full bg-grip transition-opacity',
          props.panel.resizing()
            ? 'opacity-0'
            : 'group-hover/handle:opacity-0 group-focus-visible/handle:opacity-0'
        ]}
      />
      <span
        aria-hidden="true"
        class={[
          'w-0.5 h-full rounded-full transition-colors',
          props.panel.resizing()
            ? 'bg-accent'
            : 'bg-transparent group-hover/handle:bg-text-muted group-focus-visible/handle:bg-accent'
        ]}
      />
    </div>
  );
}
