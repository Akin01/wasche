import { For, Show } from 'solid-js';
import { CheckCheck, Plus } from '../../icons';
import type { TemplateVariable } from './TemplateField';

const GROUPS: TemplateVariable['group'][] = ['Contact', 'Sender', 'Imported'];

/**
 * The variables a template can use, grouped, each with what it fills in for the first recipient
 * (or sender), so the value is visible before inserting it. Variables already in the template
 * are marked with how often they appear.
 */
export default function VariablePalette(props: {
  variables: TemplateVariable[];
  /** Uses of each variable key in the template. */
  usage: Map<string, number>;
  /** Whose values the examples show, e.g. the first recipient's name. */
  exampleSource?: string;
  onInsert: (key: string) => void;
}) {
  const inGroup = (group: TemplateVariable['group']) =>
    props.variables.filter((v) => v.group === group);

  return (
    <div class="space-y-2.5" role="group" aria-labelledby="variable-palette-title">
      <div class="flex items-baseline justify-between gap-3 flex-wrap">
        <span id="variable-palette-title" class="text-[11px] font-semibold text-text-secondary">
          Variables
        </span>
        <span class="text-[11px] text-text-muted">
          {props.exampleSource
            ? `Click to insert at the cursor. Examples from ${props.exampleSource}.`
            : 'Click to insert at the cursor.'}
        </span>
      </div>
      <For each={GROUPS}>
        {(group) => (
          <Show when={inGroup(group).length > 0}>
            <div class="space-y-1">
              <span class="block text-[11px] text-text-muted">{group}</span>
              <div class="flex flex-wrap gap-1.5">
                <For each={inGroup(group)}>
                  {(v) => {
                    const uses = () => props.usage.get(v.key) ?? 0;
                    return (
                      <button
                        type="button"
                        class={[
                          'group h-7 max-w-full pl-2 pr-2.5 rounded-md border inline-flex items-center gap-1.5 outline-none transition-colors focus-visible:ring-2 focus-visible:ring-accent/70',
                          uses() > 0
                            ? 'border-accent/45 bg-accent/10'
                            : 'border-border-light bg-card hover:border-accent/60'
                        ]}
                        title={`${v.hint}. Inserts {${v.key}} at the cursor.`}
                        aria-label={`Insert {${v.key}}, ${v.hint}${v.example ? `, for example ${v.example}` : ''}${uses() > 0 ? `, used ${uses()} ${uses() === 1 ? 'time' : 'times'}` : ''}`}
                        onClick={() => props.onInsert(v.key)}
                      >
                        <Show
                          when={uses() > 0}
                          fallback={
                            <Plus
                              size={12}
                              class="shrink-0 text-text-muted group-hover:text-accent"
                              aria-hidden="true"
                            />
                          }
                        >
                          <CheckCheck size={12} class="shrink-0 text-accent" aria-hidden="true" />
                        </Show>
                        <span
                          class={[
                            'font-mono text-[11.5px] whitespace-nowrap',
                            uses() > 0 ? 'text-accent' : 'text-text-main group-hover:text-accent'
                          ]}
                        >
                          {`{${v.key}}`}
                        </span>
                        <Show when={uses() > 1}>
                          <span class="text-[11px] text-accent/80 tabular-nums" aria-hidden="true">
                            ×{uses()}
                          </span>
                        </Show>
                        <Show when={v.example}>
                          <span
                            class="min-w-0 max-w-28 truncate border-l border-border-light pl-1.5 text-[11px] text-text-muted"
                            aria-hidden="true"
                          >
                            {v.example}
                          </span>
                        </Show>
                      </button>
                    );
                  }}
                </For>
              </div>
            </div>
          </Show>
        )}
      </For>
    </div>
  );
}
