import { omit } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Tooltip } from '@kobalte/core/tooltip';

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
        <Tooltip.Content class="tip">{props.tip}</Tooltip.Content>
      </Tooltip.Portal>
    </Tooltip>
  );
}
