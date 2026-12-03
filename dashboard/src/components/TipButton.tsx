import { omit } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Tooltip } from '@kobalte/core/tooltip';

/** The dark tooltip bubble, as in the main sidebar. */
export const TIP_CLASS =
  'bg-[#182229] border border-[#2a3942] text-xs px-2.5 py-1 rounded-lg text-[#e9edef] z-50 shadow-xl max-w-64';

/**
 * An icon button with a tooltip on hover and keyboard focus. Disabled buttons get no pointer
 * events, so a button whose tooltip explains why it is unavailable uses `aria-disabled` instead.
 */
export default function TipButton(
  props: JSX.ButtonHTMLAttributes<HTMLButtonElement> & {
    tip: JSX.Element;
    placement?: 'top' | 'bottom' | 'left' | 'right';
  }
) {
  const rest = omit(props, 'tip', 'placement');
  return (
    <Tooltip openDelay={300} placement={props.placement ?? 'top'} gutter={6}>
      <Tooltip.Trigger type="button" {...rest} />
      <Tooltip.Portal>
        <Tooltip.Content class={TIP_CLASS}>{props.tip}</Tooltip.Content>
      </Tooltip.Portal>
    </Tooltip>
  );
}
