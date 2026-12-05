import { createMemo, createSignal, onSettled, Show, For } from 'solid-js';
import { Popover } from '@kobalte/core/popover';
import {
  accounts,
  campaigns,
  switchView,
  controlCampaign,
  deleteCampaign,
  addCampaignSender,
  removeCampaignSender,
  updateCampaignDelayRange,
  showToast,
  setActiveModal
} from '../store';
import { getAccountStatusState } from '../types';
import type { Campaign, CampaignRun, Recipient } from '../types';
import {
  ArrowLeft,
  Play,
  Pause,
  Square,
  RotateCw,
  RefreshCw,
  Trash2,
  Plus,
  Check,
  X,
  Smartphone,
  Users,
  CheckCheck,
  AlertCircle,
  Pencil,
  Clock,
  FileText,
  History,
  Copy,
  Send
} from '../../icons';
import { MaskedPhone } from '../MaskedPhone';
import Segmented from '../Segmented';
import DelayRangeFields, { delayRangeError } from '../DelayRangeFields';

export default function CampaignMacroCards(props: {
  campaign: Campaign;
  runs: CampaignRun[];
  recipients: Recipient[];
  currentRun: CampaignRun | null;
  detailTab: 'contacts' | 'template' | 'runs';
  setDetailTab: (tab: 'contacts' | 'template' | 'runs') => void;
}) {
  const [senderDropdownOpen, setSenderDropdownOpen] = createSignal(false);
  const [editingDelay, setEditingDelay] = createSignal(false);
  // Follow the stored range; the memos keep a poll that brings the same range from resetting
  // what is being typed.
  const storedMin = createMemo(() => props.campaign.min_delay_secs || 20);
  const storedMax = createMemo(() => props.campaign.max_delay_secs || 45);
  const [minDelayInput, setMinDelayInput] = createSignal(() => storedMin());
  const [maxDelayInput, setMaxDelayInput] = createSignal(() => storedMax());
  let senderDropdownRef: HTMLDivElement | undefined;
  let delayEditBtn: HTMLButtonElement | undefined;
  let delayMinInput: HTMLInputElement | undefined;
  const [savingDelay, setSavingDelay] = createSignal(false);
  const delayError = () => delayRangeError(minDelayInput(), maxDelayInput());
  const openDelay = () => {
    setMinDelayInput(props.campaign.min_delay_secs);
    setMaxDelayInput(props.campaign.max_delay_secs);
    setEditingDelay(true);
    requestAnimationFrame(() => delayMinInput?.select());
  };
  const closeDelay = () => {
    setEditingDelay(false);
    delayEditBtn?.focus();
  };
  const saveDelay = async () => {
    if (delayError() || savingDelay()) return;
    setSavingDelay(true);
    await updateCampaignDelayRange(props.campaign.id, minDelayInput(), maxDelayInput());
    setSavingDelay(false);
    closeDelay();
  };

  const currentRunDelivered = () =>
    props.currentRun ? props.currentRun.sent_count : props.campaign.sent_count;
  const currentRunFails = () =>
    props.currentRun ? props.currentRun.failed_count : props.campaign.failed_count;
  const abortedCount = () =>
    props.recipients.filter((r) => r.status === 'cancelled' || r.status === 'aborted').length;
  const getConflictingRunningCampaign = (acc: string) => {
    const clean = acc.trim().toLowerCase();
    for (const c of campaigns()) {
      if (c.status === 'running' && c.id !== props.campaign.id) {
        if (c.account_id.trim().toLowerCase() === 'all') {
          return c;
        }
        const cAccounts = c.account_id
          .split(',')
          .map((s) => s.trim().toLowerCase())
          .filter(Boolean);
        if (cAccounts.includes(clean)) {
          return c;
        }
      }
    }
    return null;
  };

  onSettled(() => {
    const handleOutsideClick = (e: MouseEvent) => {
      const target = e.target as Node;
      if (senderDropdownOpen() && senderDropdownRef && !senderDropdownRef.contains(target)) {
        setSenderDropdownOpen(false);
      }
    };
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        setSenderDropdownOpen(false);
        if (editingDelay()) closeDelay();
      }
    };
    document.addEventListener('mousedown', handleOutsideClick);
    document.addEventListener('keydown', handleKeyDown);
    return () => {
      document.removeEventListener('mousedown', handleOutsideClick);
      document.removeEventListener('keydown', handleKeyDown);
    };
  });

  return (
    <>
      <div class="flex items-center justify-between flex-wrap gap-4">
        <button
          style={{ border: '1px solid var(--color-border-light)', background: 'var(--color-card)' }}
          class="h-8 px-3 leading-(--text-xs--line-height)"
          onClick={() => switchView('campaigns')}
          title="Back to campaigns"
        >
          <ArrowLeft size={14} />
          <span>Back</span>
        </button>

        <div class="flex items-center gap-2 flex-wrap">
          <Show when={props.campaign.status === 'pending' || props.campaign.status === 'draft'}>
            <button
              class="h-8 px-3.5 leading-(--text-xs--line-height) shadow-xs active:scale-95"
              onClick={() => controlCampaign(props.campaign.id, 'resume')}
            >
              <Play size={13} />
              <span>Start campaign</span>
            </button>
          </Show>

          <Show when={props.campaign.status === 'running'}>
            <button
              class="h-8 px-3.5 leading-(--text-xs--line-height) shadow-xs active:scale-95"
              onClick={() => controlCampaign(props.campaign.id, 'pause')}
            >
              <Pause size={13} />
              <span>Pause</span>
            </button>
          </Show>

          <Show when={props.campaign.status === 'paused'}>
            <button
              class="h-8 px-3.5 leading-(--text-xs--line-height) shadow-xs active:scale-95"
              onClick={() => controlCampaign(props.campaign.id, 'resume')}
            >
              <Play size={13} />
              <span>Resume</span>
            </button>
          </Show>

          <Show when={props.campaign.status === 'running' || props.campaign.status === 'paused'}>
            <button
              class="h-8 px-3.5 leading-(--text-xs--line-height) shadow-xs active:scale-95"
              title="Abort the current run"
              onClick={() =>
                setActiveModal({
                  type: 'confirm',
                  title: 'Abort campaign',
                  message: `Abort the current run of '${props.campaign.name}'? Queued messages will be cancelled.`,
                  onConfirm: () => controlCampaign(props.campaign.id, 'abort')
                })
              }
            >
              <Square size={11} fill="currentColor" />
              <span>Abort</span>
            </button>
          </Show>

          <Show when={props.campaign.status === 'completed' || props.campaign.status === 'aborted'}>
            <button
              class="h-8 px-3.5 leading-(--text-xs--line-height) shadow-xs active:scale-95"
              onClick={() => controlCampaign(props.campaign.id, 'rerun')}
            >
              <RotateCw size={13} />
              <span>Re-run all</span>
            </button>
          </Show>

          <Show
            when={
              (props.campaign.new_count ?? 0) > 0 &&
              (props.campaign.status === 'completed' ||
                props.campaign.status === 'failed' ||
                props.campaign.status === 'aborted')
            }
          >
            <button
              class="h-8 px-3.5 leading-(--text-xs--line-height) shadow-xs active:scale-95"
              title="Send only to the new target contacts, in a new run"
              onClick={() => controlCampaign(props.campaign.id, 'send_new')}
            >
              <Send size={13} />
              <span>Send to new ({props.campaign.new_count})</span>
            </button>
          </Show>

          <Show when={abortedCount() > 0 && props.campaign.status !== 'running'}>
            <button
              class="h-8 px-3.5 leading-(--text-xs--line-height) shadow-xs active:scale-95"
              title="Resend all aborted messages in a new run"
              onClick={() => controlCampaign(props.campaign.id, 'resend_aborted')}
            >
              <RotateCw size={12} />
              <span>Resend aborted ({abortedCount()})</span>
            </button>
          </Show>

          <Show when={props.campaign.failed_count > 0}>
            <button
              class="h-8 px-3.5 leading-(--text-xs--line-height) shadow-xs active:scale-95"
              title="Retry only failed recipients in a new run"
              onClick={() => controlCampaign(props.campaign.id, 'retry_failed')}
            >
              <RefreshCw size={13} />
              <span>Retry failed ({props.campaign.failed_count})</span>
            </button>
          </Show>

          <button
            class="h-8 px-3.5 leading-(--text-xs--line-height) shadow-xs active:scale-95"
            title="Copy this campaign into a new draft"
            onClick={() =>
              setActiveModal({
                type: 'duplicate_campaign',
                campaignId: props.campaign.id,
                currentName: props.campaign.name,
                targetCount: props.campaign.total_count
              })
            }
          >
            <Copy size={13} />
            <span>Duplicate</span>
          </button>

          <button
            class="h-8 px-3.5 leading-(--text-xs--line-height) shadow-xs active:scale-95"
            onClick={() =>
              setActiveModal({
                type: 'confirm',
                title: 'Delete campaign',
                message: `Permanently delete campaign '${props.campaign.name}'? This cannot be undone.`,
                onConfirm: () => deleteCampaign(props.campaign.id)
              })
            }
          >
            <Trash2 size={13} />
            <span>Delete</span>
          </button>
        </div>
      </div>

      {/* Top 4 macro cards. Phones: sender and delay span the row, the two counts share one,
          icon tiles are dropped and padding tightens, so the cards take half the height. */}
      <div class="grid grid-cols-2 lg:grid-cols-4 gap-4 max-sm:gap-2.5">
        {/* 1. Sender Account / Multi-Sender Pool Stat Card */}
        {(() => {
          const poolList = () => {
            if (props.campaign.account_id.trim().toLowerCase() === 'all') {
              return accounts().map((a) => a.account_id);
            }
            return props.campaign.account_id
              .split(',')
              .map((s) => s.trim())
              .filter(Boolean);
          };
          const isMulti = () => poolList().length > 1;

          return (
            <div class="metric-card max-sm:p-3 col-span-2 sm:col-span-1 flex-col relative">
              <div class="flex items-center justify-between w-full mb-1">
                <span class="text-[11px] font-semibold text-text-muted">
                  {isMulti() ? 'Sender pool' : 'Sender account'}
                </span>
                <div class="flex items-center gap-1.5">
                  <Show when={isMulti()}>
                    <span class="text-[11px] font-bold text-accent bg-accent/15 border border-accent/30 px-2 py-0.5 rounded-full flex items-center gap-1 tabular-nums">
                      <Users size={10} />
                      <span>{poolList().length} senders</span>
                    </span>
                  </Show>
                  {/* Choose Senders Dropdown Popover */}
                  <div class="relative" ref={senderDropdownRef}>
                    <button
                      type="button"
                      style={{
                        background: 'color-mix(in oklab, var(--color-accent) 12%, transparent)',
                        border:
                          '1px solid color-mix(in oklab, var(--color-accent) 30%, transparent)',
                        color: 'var(--color-accent)'
                      }}
                      class="h-6 px-2.5 shadow-none"
                      title="Choose sender accounts"
                      onClick={() => setSenderDropdownOpen(!senderDropdownOpen())}
                    >
                      <Plus size={11} stroke-width={2.5} />
                      <span>Sender</span>
                    </button>
                    <Show when={senderDropdownOpen()}>
                      <div class="absolute right-0 top-full mt-1.5 bg-card border border-border-light rounded-xl shadow-dropdown p-2.5 z-50 min-w-[260px] max-w-[320px] max-h-[340px] overflow-y-auto space-y-2 animate-popover">
                        {/* Header */}
                        <div class="flex items-center justify-between pb-1.5 border-b border-border px-0.5">
                          <span class="text-[11px] font-bold text-text-muted tabular-nums">
                            Choose senders ({poolList().length}/{accounts().length})
                          </span>
                          <Show when={accounts().length > 1}>
                            <button
                              type="button"
                              class=""
                              onClick={async () => {
                                for (const acc of accounts()) {
                                  if (!poolList().includes(acc.account_id)) {
                                    await addCampaignSender(props.campaign.id, acc.account_id);
                                  }
                                }
                              }}
                            >
                              Select all
                            </button>
                          </Show>
                        </div>

                        {/* Account List */}
                        <div class="space-y-1">
                          <Show
                            when={accounts().length > 0}
                            fallback={
                              <div class="py-4 text-center text-xs text-text-muted">
                                No accounts connected. Connect one in Devices.
                              </div>
                            }
                          >
                            <For each={accounts()}>
                              {(acc) => {
                                const isSelected = () => poolList().includes(acc.account_id);
                                const status = () => getAccountStatusState(acc.status);
                                const isOnline = () => status() === 'Connected';

                                return (
                                  <div
                                    class={[
                                      'p-2 rounded-lg flex items-center justify-between cursor-pointer text-xs transition-all border',
                                      isSelected()
                                        ? 'bg-accent/10 border-accent/50 text-text-main'
                                        : 'bg-transparent border-transparent text-text-muted hover:bg-surface hover:text-text-main'
                                    ]}
                                    onClick={async () => {
                                      if (isSelected()) {
                                        if (poolList().length > 1) {
                                          await removeCampaignSender(
                                            props.campaign.id,
                                            acc.account_id
                                          );
                                        } else {
                                          showToast(
                                            'A campaign needs at least one sender account',
                                            'info'
                                          );
                                        }
                                      } else {
                                        await addCampaignSender(props.campaign.id, acc.account_id);
                                      }
                                    }}
                                  >
                                    <div class="flex items-center gap-2 min-w-0">
                                      {/* Checkbox indicator */}
                                      <div
                                        class={[
                                          'w-4 h-4 rounded border flex items-center justify-center shrink-0 transition-colors',
                                          isSelected()
                                            ? 'bg-accent border-accent text-panel'
                                            : 'bg-panel border-border-light'
                                        ]}
                                      >
                                        <Show when={isSelected()}>
                                          <Check size={11} stroke-width={3} />
                                        </Show>
                                      </div>

                                      {/* Initial Avatar */}
                                      <div class="w-5 h-5 rounded-full bg-accent/20 text-accent font-bold text-[11px] flex items-center justify-center shrink-0">
                                        {acc.account_id.charAt(0).toUpperCase()}
                                      </div>

                                      {/* Name & Phone */}
                                      <div class="min-w-0">
                                        <div class="flex items-center gap-1.5 flex-wrap">
                                          <span class="font-medium text-xs text-text-main truncate">
                                            {acc.account_id}
                                          </span>
                                          <Show when={acc.is_active}>
                                            <span class="text-[11px] font-bold text-accent bg-accent/20 px-1 rounded">
                                              Active
                                            </span>
                                          </Show>
                                          <Show
                                            when={getConflictingRunningCampaign(acc.account_id)}
                                          >
                                            {(b) => (
                                              <span class="text-[11px] font-semibold text-warning bg-warning/15 border border-warning/30 px-1 rounded">
                                                Busy in #{b().id}
                                              </span>
                                            )}
                                          </Show>
                                        </div>
                                        <Show when={acc.phone_number}>
                                          <div class="text-[11px] font-mono text-text-muted truncate">
                                            <MaskedPhone value={`+${acc.phone_number}`} />
                                          </div>
                                        </Show>
                                      </div>
                                    </div>

                                    {/* Status Dot */}
                                    <div class="flex items-center gap-1 shrink-0 ml-2">
                                      <span
                                        class={[
                                          'w-1.5 h-1.5 rounded-full',
                                          isOnline() ? 'bg-accent' : 'bg-text-muted'
                                        ]}
                                      />
                                      <span class="text-[11px] text-text-muted capitalize">
                                        {status()}
                                      </span>
                                    </div>
                                  </div>
                                );
                              }}
                            </For>
                          </Show>
                        </div>

                        {/* Helpful hint when only 1 account exists */}
                        <Show when={accounts().length <= 1}>
                          <div class="pt-1.5 border-t border-border text-[11px] text-text-muted flex items-start gap-1.5 px-0.5">
                            <Smartphone size={13} class="text-accent shrink-0 mt-0.5" />
                            <span>
                              Pair more accounts in <strong>Devices</strong> to pool multiple
                              senders.
                            </span>
                          </div>
                        </Show>
                      </div>
                    </Show>
                  </div>
                </div>
              </div>

              <div class="flex items-center justify-between w-full gap-3">
                <div class="min-w-0 flex-1">
                  <Show
                    when={isMulti()}
                    fallback={
                      <div>
                        <div
                          class="text-xl font-bold text-text-main truncate flex items-center gap-2"
                          title={props.campaign.account_id}
                        >
                          <span class="truncate">{props.campaign.account_id}</span>
                          <Show when={getConflictingRunningCampaign(props.campaign.account_id)}>
                            {(busy) => (
                              <span class="text-[11px] font-semibold text-warning bg-warning/15 border border-warning/30 px-1.5 py-0.5 rounded-md shrink-0">
                                Busy in #{busy().id}
                              </span>
                            )}
                          </Show>
                        </div>
                        <span class="text-[11px] text-text-muted font-mono block mt-0.5 truncate">
                          <Show
                            when={
                              accounts().find((a) => a.account_id === props.campaign.account_id)
                                ?.phone_number
                            }
                            fallback="No phone number"
                          >
                            {(phone) => <MaskedPhone value={`+${phone()}`} />}
                          </Show>
                        </span>
                      </div>
                    }
                  >
                    <div>
                      <div class="text-xl font-bold text-text-main flex items-baseline gap-1.5 tabular-nums">
                        <span>{poolList().length}</span>
                        <span class="text-xs font-normal text-text-muted">senders</span>
                      </div>
                      {/* Sender Account Chips with Remove button */}
                      <div class="flex items-center gap-1.5 mt-1.5 overflow-x-auto pb-0.5 max-w-full">
                        <For each={poolList()}>
                          {(acc) => {
                            const busy = () => getConflictingRunningCampaign(acc);
                            return (
                              <span
                                class={[
                                  'inline-flex items-center gap-1 px-1.5 py-0.5 rounded-md border text-[11px] font-medium shrink-0 group',
                                  busy()
                                    ? 'bg-warning/10 border-warning/40 text-warning'
                                    : 'bg-surface border-border-light text-text-main'
                                ]}
                              >
                                <span
                                  class={[
                                    'w-4 h-4 rounded-full font-bold text-[11px] leading-none flex items-center justify-center',
                                    busy()
                                      ? 'bg-warning/20 text-warning'
                                      : 'bg-accent/20 text-accent'
                                  ]}
                                >
                                  {acc.charAt(0).toUpperCase()}
                                </span>
                                <span class="truncate max-w-[70px]">{acc}</span>
                                <Show when={busy()}>
                                  {(b) => (
                                    <span class="text-[11px] font-semibold text-warning">
                                      (Busy in #{b().id})
                                    </span>
                                  )}
                                </Show>
                                <Show when={poolList().length > 1}>
                                  <button
                                    type="button"
                                    class="p-0.5"
                                    title={`Remove '${acc}' from campaign`}
                                    onClick={() => removeCampaignSender(props.campaign.id, acc)}
                                  >
                                    <X size={10} />
                                  </button>
                                </Show>
                              </span>
                            );
                          }}
                        </For>
                      </div>
                    </div>
                  </Show>
                </div>

                <div class="metric-icon-wrap max-sm:hidden shrink-0">
                  <Show when={isMulti()} fallback={<Smartphone size={20} />}>
                    <Users size={20} />
                  </Show>
                </div>
              </div>
            </div>
          );
        })()}

        <div class="metric-card max-sm:p-3">
          <div class="metric-info">
            <div class="metric-label">
              {props.currentRun
                ? `Run #${props.currentRun?.run_number} delivered`
                : 'Total messages delivered'}
            </div>
            <div class="metric-val leading-(--text-xl--line-height) text-text-main flex items-baseline gap-1.5 max-sm:text-xl tabular-nums">
              <span>{currentRunDelivered()}</span>
              <span class="text-xs font-normal text-text-muted">sent</span>
            </div>
            <Show when={(props.campaign?.total_sent_all_runs ?? 0) > currentRunDelivered()}>
              <span
                class="text-[11px] text-text-muted block tabular-nums mt-0.5"
                title="Total messages sent across all historical runs of this campaign"
              >
                {props.campaign?.total_sent_all_runs} across {props.runs.length} runs
              </span>
            </Show>
          </div>
          <div class="metric-icon-wrap max-sm:hidden">
            <CheckCheck size={20} />
          </div>
        </div>

        <div class="metric-card max-sm:p-3">
          <div class="metric-info">
            <div class="metric-label">
              {props.currentRun ? `Run #${props.currentRun?.run_number} failed` : 'Total failed'}
            </div>
            <div class="metric-val leading-(--text-xl--line-height) text-text-main flex items-baseline gap-1.5 max-sm:text-xl tabular-nums">
              <span>{currentRunFails()}</span>
              <span class="text-xs font-normal text-text-muted">failed</span>
            </div>
          </div>
          <div class={['metric-icon-wrap max-sm:hidden', currentRunFails() > 0 ? '' : '']}>
            <AlertCircle size={20} />
          </div>
        </div>

        {/* 4. Delay between messages card */}
        <div class="metric-card max-sm:p-3 col-span-2 sm:col-span-1 flex-col">
          <div class="flex items-center justify-between w-full mb-1">
            <span class="text-[11px] font-semibold text-text-muted">Delay between messages</span>
            <button
              ref={delayEditBtn}
              type="button"
              aria-haspopup="dialog"
              aria-expanded={editingDelay() ? 'true' : 'false'}
              style={{
                background: 'color-mix(in oklab, var(--color-accent) 12%, transparent)',
                border: '1px solid color-mix(in oklab, var(--color-accent) 30%, transparent)',
                color: 'var(--color-accent)'
              }}
              class="h-6 px-2.5 shadow-none outline-none focus-visible:ring-2 focus-visible:ring-accent/70"
              onClick={() => (editingDelay() ? closeDelay() : openDelay())}
              title="Edit the delay between messages"
            >
              <Pencil size={11} />
              <span>Edit</span>
            </button>
            {/* Editing happens in a popover so the card keeps showing the saved range. */}
            <Popover
              open={editingDelay()}
              onOpenChange={(open) => {
                if (!open) closeDelay();
              }}
              anchorRef={() => delayEditBtn}
              placement="bottom-end"
              gutter={8}
            >
              <Popover.Portal>
                <Popover.Content
                  role="dialog"
                  aria-label="Delay between messages"
                  class="z-50 w-80 max-w-[calc(100vw-2rem)] rounded-xl border border-border-light bg-card shadow-dropdown outline-none animate-popover"
                  onOpenAutoFocus={(e) => e.preventDefault()}
                  onCloseAutoFocus={(e) => e.preventDefault()}
                >
                  <form
                    class="p-3.5 space-y-3"
                    onSubmit={(e) => {
                      e.preventDefault();
                      void saveDelay();
                    }}
                  >
                    <div>
                      <p class="text-xs font-semibold text-text-main m-0">Delay between messages</p>
                      <p class="text-[11px] text-text-muted m-0 mt-0.5 leading-snug">
                        Each message waits a random time in this range.
                      </p>
                    </div>
                    <DelayRangeFields
                      min={minDelayInput()}
                      max={maxDelayInput()}
                      onChange={(min, max) => {
                        setMinDelayInput(min);
                        setMaxDelayInput(max);
                      }}
                      minRef={(el) => (delayMinInput = el)}
                    />
                    <div class="flex justify-end gap-1.5 pt-2.5 -mx-3.5 px-3.5 border-t border-border-light">
                      <button
                        type="button"
                        class="h-7 px-2.5 rounded-md text-xs font-medium border border-border-light bg-surface text-text-secondary hover:text-text-main hover:bg-surface-hover outline-none focus-visible:ring-2 focus-visible:ring-accent/70"
                        onClick={closeDelay}
                      >
                        Cancel
                      </button>
                      <button
                        type="submit"
                        disabled={!!delayError() || savingDelay()}
                        class="h-7 px-2.5 rounded-md text-xs font-semibold border border-accent bg-accent text-bg hover:bg-accent-light disabled:opacity-50 outline-none focus-visible:ring-2 focus-visible:ring-white/70"
                      >
                        <Check size={12} stroke-width={2.5} />
                        {savingDelay() ? 'Saving…' : 'Save'}
                      </button>
                    </div>
                  </form>
                </Popover.Content>
              </Popover.Portal>
            </Popover>
          </div>

          <div class="flex items-center justify-between w-full gap-3">
            <div class="min-w-0 flex-1">
              <div class="metric-val leading-(--text-xl--line-height) text-text-main max-sm:text-xl tabular-nums">
                {props.campaign.min_delay_secs}s &ndash; {props.campaign.max_delay_secs}s
              </div>
              <span class="text-[11px] text-text-muted block mt-0.5">Random delay per message</span>
            </div>

            <div class="metric-icon-wrap max-sm:hidden shrink-0">
              <Clock size={20} />
            </div>
          </div>
        </div>
      </div>

      {/* Subviews: Target Contacts / Message Template / Run Logs */}
      <div class="mb-4">
        <Segmented
          mode="tabs"
          size="md"
          fill
          label="Campaign sections"
          class="w-full max-w-[560px]"
          options={[
            {
              value: 'contacts' as const,
              icon: Users,
              // Short labels on phones, where three full labels truncate.
              label: (
                <>
                  <span class="max-sm:hidden">Target contacts ({props.recipients.length})</span>
                  <span class="sm:hidden">
                    Contacts <span class="tabular-nums opacity-70">{props.recipients.length}</span>
                  </span>
                </>
              )
            },
            {
              value: 'template' as const,
              icon: FileText,
              label: (
                <>
                  <span class="max-sm:hidden">Message template</span>
                  <span class="sm:hidden">Template</span>
                </>
              )
            },
            {
              value: 'runs' as const,
              icon: History,
              label: (
                <>
                  <span class="max-sm:hidden">Run logs ({props.runs.length})</span>
                  <span class="sm:hidden">
                    Logs <span class="tabular-nums opacity-70">{props.runs.length}</span>
                  </span>
                </>
              )
            }
          ]}
          value={props.detailTab}
          onChange={props.setDetailTab}
        />
      </div>
    </>
  );
}
