import { Show } from 'solid-js';
import { senderProfileName } from './store';

/**
 * Warns that `{sender_name}` renders empty for senders without a WhatsApp profile name, and
 * points to `{device_name}`, which every sender has. Shown only while the template uses a
 * profile-name variable.
 */
export default function SenderNameHint(props: {
  senderIds: string[];
  usesSenderVar: boolean;
  class?: string;
}) {
  const unnamed = () => props.senderIds.filter((id) => !senderProfileName(id));
  return (
    <Show when={props.usesSenderVar && unnamed().length > 0}>
      <div
        role="status"
        class={[
          'rounded-lg border border-warning/30 bg-warning/10 px-3 py-2 text-[11px] text-text-secondary',
          props.class
        ]}
      >
        <span class="font-mono text-warning">{unnamed().join(', ')}</span>{' '}
        {unnamed().length === 1 ? 'has' : 'have'} no WhatsApp profile name, so{' '}
        <code class="font-mono">{'{sender_name}'}</code> is empty in{' '}
        {unnamed().length === 1 ? 'its' : 'their'} messages.{' '}
        <code class="font-mono">{'{device_name}'}</code> always has a value.
      </div>
    </Show>
  );
}
