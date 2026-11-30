import { createSignal, createMemo, For, Show } from 'solid-js';
import {
  campaigns,
  campaignsLoaded,
  switchView,
  controlCampaign,
  renameCampaign,
  setActiveModal
} from './store';
import { Progress } from '@kobalte/core/progress';
import { Checkbox } from '@kobalte/core/checkbox';
import { Pencil, Trash2, Plus, Check, X, Search } from 'lucide-solid';

const numberFormat = new Intl.NumberFormat();

export default function CampaignsView() {
  const [selectedCampaignIds, setSelectedCampaignIds] = createSignal<number[]>([]);
  const [editingId, setEditingId] = createSignal<number | null>(null);
  const [editingName, setEditingName] = createSignal<string>('');

  const [searchQuery, setSearchQuery] = createSignal('');

  const filteredCampaigns = createMemo(() => {
    const q = searchQuery().toLowerCase().trim();
    if (!q) return campaigns();
    return campaigns().filter(
      (c) =>
        c.name.toLowerCase().includes(q) ||
        c.account_id.toLowerCase().includes(q) ||
        c.status.toLowerCase().includes(q)
    );
  });
  const activeCount = () => campaigns().filter((c) => c.status === 'running').length;
  const completedCount = () => campaigns().filter((c) => c.status === 'completed').length;
  const totalSent = () =>
    campaigns().reduce(
      (acc, c) =>
        acc +
        (c.total_sent_all_runs !== undefined && c.total_sent_all_runs !== null
          ? c.total_sent_all_runs
          : c.sent_count),
      0
    );

  const toggleSelectCampaign = (id: number, checked: boolean) => {
    if (checked) {
      setSelectedCampaignIds((prev) => [...prev, id]);
    } else {
      setSelectedCampaignIds((prev) => prev.filter((item) => item !== id));
    }
  };

  const handleSaveInlineEdit = async (id: number) => {
    const newName = editingName().trim();
    if (newName) {
      await renameCampaign(id, newName);
    }
    setEditingId(null);
  };

  const handleMultiDelete = () => {
    const ids = selectedCampaignIds();
    if (ids.length === 0) return;
    setActiveModal({
      type: 'confirm',
      title: 'Delete selected campaigns',
      message: `Permanently delete ${ids.length} selected campaign${ids.length === 1 ? '' : 's'}? Their recipient queues and delivery logs will be deleted too. This cannot be undone.`,
      onConfirm: async () => {
        for (const id of ids) {
          await controlCampaign(id, 'delete');
        }
        setSelectedCampaignIds([]);
      }
    });
  };

  const stats = () => [
    { label: 'Campaigns', value: campaigns().length },
    { label: 'Running', value: activeCount(), live: activeCount() > 0 },
    { label: 'Completed', value: completedCount() },
    { label: 'Messages sent', value: totalSent() }
  ];

  return (
    <div class="space-y-6">
      {/* One strip of campaign totals */}
      <dl class="mt-0 grid grid-cols-2 sm:grid-cols-4 rounded-xl border border-[#2a3942] bg-[#111b21] divide-[#2a3942] max-sm:[&>div:nth-child(odd)]:border-r max-sm:[&>div:nth-child(-n+2)]:border-b sm:divide-x">
        <For each={stats()}>
          {(s) => (
            <div class="px-4 py-3 min-w-0 border-[#2a3942]">
              <dt class="text-[11px] text-[#8696a0] flex items-center gap-1.5">
                <Show when={s.live}>
                  <span class="w-1.5 h-1.5 rounded-full bg-[#00a884]" aria-hidden="true" />
                </Show>
                {s.label}
              </dt>
              <dd
                class={`m-0 mt-0.5 text-lg font-semibold tabular-nums ${s.live ? 'text-[#00a884]' : 'text-[#e9edef]'}`}
              >
                <Show
                  when={campaignsLoaded()}
                  fallback={
                    <span
                      class="inline-block w-8 h-5 align-middle rounded bg-[#202c33]"
                      aria-label="Loading"
                    />
                  }
                >
                  {numberFormat.format(s.value)}
                </Show>
              </dd>
            </div>
          )}
        </For>
      </dl>

      {/* Toolbar: search and the primary action (totals live in the strip above) */}
      <div class="flex items-center justify-between flex-wrap gap-3 px-0">
        <div class="flex items-center gap-3 min-w-0">
          {/* Search Input Bar */}
          <div class="relative w-64 sm:w-72">
            <Search size={13} class="absolute left-2.5 top-1/2 -translate-y-1/2 text-[#8696a0]" />
            <input
              type="text"
              placeholder="Search by name, sender or status"
              aria-label="Search campaigns"
              class="w-full bg-[#111b21] border border-[#2a3942] rounded-lg pl-8 pr-7 h-8 text-xs text-[#e9edef] placeholder-[#8696a0] focus:outline-none focus:border-[#00a884] transition-colors"
              value={searchQuery()}
              onInput={(e) => setSearchQuery(e.currentTarget.value)}
            />
            <Show when={searchQuery()}>
              <button
                type="button"
                aria-label="Clear search"
                class="absolute right-2 top-1/2 -translate-y-1/2 w-4 h-4 p-0! border-0! bg-transparent! rounded flex items-center justify-center text-[#8696a0] hover:text-[#e9edef] cursor-pointer outline-none focus-visible:ring-2 focus-visible:ring-accent/70"
                onClick={() => setSearchQuery('')}
              >
                <X size={12} />
              </button>
            </Show>
          </div>
          <Show when={searchQuery()}>
            <span class="text-xs text-[#8696a0] tabular-nums whitespace-nowrap" aria-live="polite">
              {filteredCampaigns().length} of {campaigns().length}
            </span>
          </Show>
        </div>

        <div class="flex items-center gap-3">
          {/* Create or Multi-Delete Button */}
          <Show
            when={selectedCampaignIds().length > 0}
            fallback={
              <button
                class="btn-accent h-8 px-3 text-xs font-medium flex items-center gap-1.5 rounded-lg cursor-pointer"
                onClick={() => setActiveModal({ type: 'create_campaign' })}
              >
                <Plus size={13} />
                <span>Create</span>
              </button>
            }
          >
            <button
              class="btn-danger h-8 px-3 text-xs font-medium flex items-center gap-1.5 rounded-lg cursor-pointer animate-fade"
              onClick={handleMultiDelete}
            >
              <Trash2 size={13} />
              <span>Delete ({selectedCampaignIds().length})</span>
            </button>
          </Show>
        </div>
      </div>

      {/* Campaigns Table Card */}
      <div class="card p-0 overflow-hidden">
        <div class="table-responsive">
          <table class="data-table">
            <thead>
              <tr>
                {/* Multi-Select All Checkbox Column */}
                <th style={{ width: '40px', 'text-align': 'center' }}>
                  <Checkbox
                    checked={
                      filteredCampaigns().length > 0 &&
                      filteredCampaigns().every((c) => selectedCampaignIds().includes(c.id))
                    }
                    onChange={(checked) => {
                      if (checked) {
                        setSelectedCampaignIds(filteredCampaigns().map((c) => c.id));
                      } else {
                        setSelectedCampaignIds([]);
                      }
                    }}
                  >
                    <Checkbox.Input class="sr-only" />
                    <Checkbox.Control class="w-4 h-4 rounded border border-[#2a3942] bg-[#182229] flex items-center justify-center cursor-pointer">
                      <Checkbox.Indicator>
                        <Check size={11} class="text-[#00a884]" />
                      </Checkbox.Indicator>
                    </Checkbox.Control>
                  </Checkbox>
                </th>
                <th style={{ width: '50px' }}>#</th>
                <th>Campaign name</th>
                <th>Sender</th>
                <th>Status</th>
                <th style={{ 'min-width': '180px' }}>Delivered</th>
                <th>Delay</th>
              </tr>
            </thead>
            <tbody>
              <Show
                when={filteredCampaigns().length > 0}
                fallback={
                  <tr>
                    <td colspan="7" class="text-center py-12 text-[#8696a0]">
                      <Show
                        when={searchQuery()}
                        fallback={
                          campaignsLoaded()
                            ? 'No campaigns yet. Select Create to start one.'
                            : 'Loading campaigns…'
                        }
                      >
                        No campaigns match "{searchQuery()}".
                      </Show>
                    </td>
                  </tr>
                }
              >
                <For each={filteredCampaigns()}>
                  {(c) => {
                    const isChecked = () => selectedCampaignIds().includes(c.id);
                    const pct = () =>
                      c.total_count > 0
                        ? Math.min(100, Math.round((c.sent_count / c.total_count) * 100))
                        : 0;

                    return (
                      <tr class={isChecked() ? 'bg-[#202c33]/40' : ''}>
                        {/* Row Selection Checkbox */}
                        <td style={{ 'text-align': 'center' }}>
                          <Checkbox
                            checked={isChecked()}
                            onChange={(ch) => toggleSelectCampaign(c.id, ch)}
                          >
                            <Checkbox.Input class="sr-only" />
                            <Checkbox.Control class="w-4 h-4 rounded border border-[#2a3942] bg-[#182229] flex items-center justify-center cursor-pointer">
                              <Checkbox.Indicator>
                                <Check size={11} class="text-[#00a884]" />
                              </Checkbox.Indicator>
                            </Checkbox.Control>
                          </Checkbox>
                        </td>

                        <td>
                          <span class="code-badge">#{c.id}</span>
                        </td>

                        {/* Campaign Name with Inline Pencil Editing */}
                        <td>
                          <Show
                            when={editingId() === c.id}
                            fallback={
                              <div class="flex items-center gap-2 group">
                                <button
                                  type="button"
                                  style={{
                                    border: 'none',
                                    background: 'transparent',
                                    padding: '0',
                                    'text-align': 'left'
                                  }}
                                  class="clickable-row text-sm font-bold text-[#e9edef] hover:text-[#00a884] cursor-pointer"
                                  onClick={() => switchView('campaign-detail', c.id)}
                                >
                                  {c.name}
                                </button>
                                <button
                                  style={{
                                    border: 'none',
                                    background: 'transparent',
                                    padding: '0'
                                  }}
                                  class="text-[#8696a0] hover:text-[#00a884] opacity-50 group-hover:opacity-100 transition-opacity cursor-pointer p-0.5 flex items-center"
                                  title="Rename"
                                  onClick={(e) => {
                                    e.stopPropagation();
                                    setEditingId(c.id);
                                    setEditingName(c.name);
                                  }}
                                >
                                  <Pencil size={13} />
                                </button>
                              </div>
                            }
                          >
                            <div
                              class="flex items-center gap-1.5"
                              onClick={(e) => e.stopPropagation()}
                            >
                              <input
                                type="text"
                                class="bg-[#111b21] border border-[#00a884] rounded-lg px-2.5 py-1 text-xs text-[#e9edef] focus:outline-none focus:ring-1 focus:ring-[#00a884] min-w-[200px]"
                                value={editingName()}
                                onInput={(e) => setEditingName(e.currentTarget.value)}
                                onKeyDown={(e) => {
                                  if (e.key === 'Enter') handleSaveInlineEdit(c.id);
                                  if (e.key === 'Escape') setEditingId(null);
                                }}
                                autofocus
                              />
                              <button
                                style={{ border: 'none', background: 'transparent' }}
                                class="text-[#00a884] hover:text-[#06cf9c] cursor-pointer p-1"
                                title="Save"
                                onClick={() => handleSaveInlineEdit(c.id)}
                              >
                                <Check size={14} />
                              </button>
                              <button
                                style={{ border: 'none', background: 'transparent' }}
                                class="text-[#8696a0] hover:text-[#e9edef] cursor-pointer p-1"
                                title="Cancel"
                                onClick={() => setEditingId(null)}
                              >
                                <X size={14} />
                              </button>
                            </div>
                          </Show>
                        </td>

                        <td>
                          <span class="text-xs text-[#d1d7db] whitespace-nowrap">
                            {c.account_id}
                          </span>
                        </td>

                        <td>
                          <span class={`pill capitalize ${c.status}`}>{c.status}</span>
                        </td>

                        <td>
                          <Progress
                            value={pct()}
                            class="w-full"
                            aria-label={`${c.sent_count} of ${c.total_count} delivered`}
                          >
                            <Progress.Track class="mini-progress-bar h-1.5 bg-[#2a3942]! rounded-full overflow-hidden">
                              <Progress.Fill
                                class="mini-progress-fill h-full bg-[#00a884] rounded-full transition-all"
                                style={{ width: `${pct()}%` }}
                              />
                            </Progress.Track>
                          </Progress>
                          <div class="flex items-baseline justify-between gap-3 mt-1.5 text-xs tabular-nums whitespace-nowrap">
                            <span class="text-[#e9edef]">
                              {c.sent_count} / {c.total_count}
                            </span>
                            <span class="text-[#8696a0]">{pct()}%</span>
                          </div>
                          <Show when={(c.total_sent_all_runs ?? 0) > c.sent_count}>
                            <span class="text-[11px] text-[#8696a0] block tabular-nums whitespace-nowrap">
                              {numberFormat.format(c.total_sent_all_runs ?? 0)} sent in all runs
                            </span>
                          </Show>
                        </td>

                        <td>
                          <span class="text-xs text-[#8696a0] tabular-nums whitespace-nowrap">
                            {c.min_delay_secs}&ndash;{c.max_delay_secs}s
                          </span>
                        </td>
                      </tr>
                    );
                  }}
                </For>
              </Show>
            </tbody>
          </table>
        </div>
      </div>
    </div>
  );
}
