import { createSignal, For, Show, untrack } from 'solid-js';
import { duplicateCampaign } from '../store';
import { Copy, Info } from '../../icons';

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
      title: 'Copy the target contacts',
      detail:
        source.targets > 0
          ? 'Same numbers and template variables, queued again.'
          : 'This campaign has no target contacts yet.',
      count: source.targets,
      disabled: source.targets === 0
    },
    {
      value: false,
      title: 'Start without contacts',
      detail: 'Add or import contacts in the copy before you start it.',
      count: null,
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
      class="space-y-5"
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
          // Opens focused with the suggested name selected, so typing replaces it.
          data-autofocus
          class="w-full bg-panel border border-border-light rounded-xl px-3.5 py-2.5 text-sm text-text-main focus:outline-none focus:border-accent"
          value={name()}
          onInput={(e) => setName(e.currentTarget.value)}
        />
      </div>

      <fieldset class="min-w-0 mx-0 border-0 p-0 space-y-2">
        <legend class="text-xs font-medium text-text-muted mb-1.5">Target contacts</legend>
        <For each={choices}>
          {(choice) => {
            const selected = () => withTargets() === choice.value;
            return (
              <label
                class={[
                  'flex items-start gap-3 rounded-xl border px-4 py-3 transition-colors has-[:focus-visible]:ring-2 has-[:focus-visible]:ring-accent/70',
                  choice.disabled
                    ? 'border-border-light opacity-50 cursor-not-allowed'
                    : selected()
                      ? 'border-accent/70 bg-accent/[0.06] cursor-pointer'
                      : 'border-border-light hover:border-text-muted/60 hover:bg-surface/40 cursor-pointer'
                ]}
              >
                <input
                  type="radio"
                  name="duplicate-targets"
                  class="sr-only"
                  checked={selected()}
                  disabled={choice.disabled}
                  onChange={() => setWithTargets(choice.value)}
                />
                {/* Drawn indicator: the native radio ignores the theme on dark surfaces. */}
                <span
                  aria-hidden="true"
                  class={[
                    'mt-0.5 w-4 h-4 shrink-0 rounded-full border flex items-center justify-center transition-colors',
                    selected() ? 'border-accent' : 'border-text-muted/70 bg-card'
                  ]}
                >
                  <Show when={selected()}>
                    <span class="w-2 h-2 rounded-full bg-accent" />
                  </Show>
                </span>
                <span class="min-w-0 flex-1">
                  <span class="flex items-baseline justify-between gap-3">
                    <span class="text-sm font-medium text-text-main">{choice.title}</span>
                    <Show when={choice.count !== null && choice.count > 0}>
                      <span class="text-xs text-text-muted tabular-nums whitespace-nowrap">
                        {numberFormat.format(choice.count ?? 0)}{' '}
                        {choice.count === 1 ? 'contact' : 'contacts'}
                      </span>
                    </Show>
                  </span>
                  <span class="block text-xs text-text-muted mt-0.5">{choice.detail}</span>
                </span>
              </label>
            );
          }}
        </For>
      </fieldset>

      <div class="flex gap-2.5 rounded-xl bg-surface-sunken px-3.5 py-3 text-xs text-text-muted leading-relaxed">
        <Info size={14} class="shrink-0 mt-0.5" />
        <p class="m-0">
          Template, attachments, senders and delay come along. The copy stays a draft until you
          start it.
        </p>
      </div>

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
