import { createSignal, For, untrack } from 'solid-js';
import { duplicateCampaign } from '../store';
import { Copy } from '../../icons';

const numberFormat = new Intl.NumberFormat();

export default function DuplicateCampaignModal(props: {
  campaignId: number;
  currentName: string;
  targetCount: number;
  onClose: () => void;
}) {
  // Seeded once from the campaign being copied; the form is the user's from then on.
  const source = untrack(() => ({ name: props.currentName, targets: props.targetCount }));
  const [name, setName] = createSignal(`${source.name} (copy)`);
  const [withTargets, setWithTargets] = createSignal(source.targets > 0);
  const [saving, setSaving] = createSignal(false);

  const choices = [
    {
      value: true,
      title: `With target contacts (${numberFormat.format(source.targets)})`,
      detail: 'Same numbers and template variables, all queued again.',
      disabled: source.targets === 0
    },
    {
      value: false,
      title: 'Without target contacts',
      detail: 'Add or import contacts in the copy before starting it.',
      disabled: false
    }
  ];

  const submit = async () => {
    const value = name().trim();
    if (!value || saving()) return;
    setSaving(true);
    await duplicateCampaign(props.campaignId, withTargets(), value);
    setSaving(false);
  };

  return (
    <form
      class="space-y-4"
      onSubmit={(e) => {
        e.preventDefault();
        submit();
      }}
    >
      <div>
        <label for="duplicate-name" class="block text-xs font-medium text-text-muted mb-1.5">
          Name of the copy
        </label>
        <input
          id="duplicate-name"
          type="text"
          class="w-full bg-panel border border-border-light rounded-xl px-3.5 py-2.5 text-sm text-text-main focus:outline-none focus:border-accent"
          value={name()}
          onInput={(e) => setName(e.currentTarget.value)}
        />
      </div>

      <fieldset class="space-y-2 border-0 p-0 m-0">
        <legend class="text-xs font-medium text-text-muted mb-1.5">Target contacts</legend>
        <For each={choices}>
          {(choice) => (
            <label
              class={[
                'flex items-start gap-3 rounded-xl border px-3.5 py-3 transition-colors has-[:focus-visible]:ring-2 has-[:focus-visible]:ring-accent/70',
                choice.disabled
                  ? 'border-border-light opacity-50 cursor-not-allowed'
                  : withTargets() === choice.value
                    ? 'border-accent bg-accent/[0.08] cursor-pointer'
                    : 'border-border-light hover:border-text-muted cursor-pointer'
              ]}
            >
              <input
                type="radio"
                name="duplicate-targets"
                class="mt-0.5 accent-accent cursor-pointer disabled:cursor-not-allowed"
                checked={withTargets() === choice.value}
                disabled={choice.disabled}
                onChange={() => setWithTargets(choice.value)}
              />
              <span class="min-w-0">
                <span class="block text-sm font-medium text-text-main">{choice.title}</span>
                <span class="block text-xs text-text-muted mt-0.5">{choice.detail}</span>
              </span>
            </label>
          )}
        </For>
      </fieldset>

      <p class="text-xs text-text-muted leading-relaxed m-0">
        The template, attachments, senders and delay are copied too. The copy is a draft: nothing is
        sent until you start it.
      </p>

      <div class="modal-footer justify-end">
        <button
          type="button"
          class="btn-cancel leading-(--text-xs--line-height)"
          onClick={() => props.onClose()}
        >
          Cancel
        </button>
        <button
          type="submit"
          class="btn-accent leading-(--text-xs--line-height)"
          disabled={!name().trim() || saving()}
        >
          <Copy size={13} />
          <span>{saving() ? 'Duplicating…' : 'Duplicate campaign'}</span>
        </button>
      </div>
    </form>
  );
}
