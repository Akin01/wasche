import { For, Show } from 'solid-js';
import {
  accounts,
  setActiveAccount,
  removeAccount,
  setActiveModal,
  showToast,
  resetPairing,
  confirmPairingReset
} from './store';
import { getAccountStatusError, getAccountStatusState } from './types';
import {
  Smartphone,
  QrCode,
  KeyRound,
  RotateCcw,
  Send,
  Pencil,
  Trash2,
  CheckCircle,
  Check,
  Plus
} from 'lucide-solid';
import { MaskedPhone, TextWithMaskedPhones } from './MaskedPhone';
import FullHistorySyncPanel from './FullHistorySyncPanel';

export default function DevicesView() {
  return (
    <div class="space-y-6">
      {/* Top Header Card */}
      <div class="card p-4 px-5 flex items-center justify-between flex-wrap gap-4">
        <div class="flex items-center gap-3">
          <div class="w-10 h-10 rounded-xl bg-surface border border-border-light flex items-center justify-center text-accent">
            <Smartphone size={20} />
          </div>
          <div>
            <h2 class="text-sm font-bold text-text-main">WhatsApp accounts</h2>
            <p class="text-xs text-text-muted">Link numbers by QR code or phone pairing code.</p>
          </div>
        </div>

        <button
          class="btn-accent leading-(--text-xs--line-height)"
          onClick={() => setActiveModal({ type: 'add_account' })}
        >
          <Plus size={13} />
          <span>Add account</span>
        </button>
      </div>

      {/* Accounts Grid */}
      <div class="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-3 gap-4">
        <Show
          when={accounts().length > 0}
          fallback={
            <div class="col-span-full card p-10 text-center text-text-muted">
              No accounts yet. Add an account to link your first number.
            </div>
          }
        >
          <For each={accounts()}>
            {(acc) => (
              <div
                class="card p-5 relative transition-all"
                style={{
                  border: acc.is_active
                    ? '1px solid var(--color-accent)'
                    : '1px solid var(--color-border)',
                  background: acc.is_active
                    ? 'color-mix(in oklab, var(--color-card) 95%, transparent)'
                    : undefined,
                  'box-shadow': 'none'
                }}
              >
                {/* Active Account Pill */}
                <Show when={acc.is_active}>
                  <div
                    style={{
                      border: '1px solid var(--color-accent)',
                      background: 'transparent',
                      color: 'var(--color-accent)',
                      'box-shadow': 'none'
                    }}
                    class="absolute top-3.5 right-3.5 px-2.5 py-0.5 rounded-full text-[11px] font-bold flex items-center gap-1"
                  >
                    <CheckCircle size={11} />
                    <span>Active</span>
                  </div>
                </Show>
                <div class="flex items-center gap-3 mb-4">
                  <div class="w-10 h-10 rounded-full bg-surface border border-border-light flex items-center justify-center text-accent font-bold text-sm shrink-0">
                    {acc.account_id.charAt(0).toUpperCase()}
                  </div>
                  <div class="min-w-0 pr-12">
                    <div class="flex items-center gap-2">
                      <strong class="text-sm text-text-main truncate">{acc.account_id}</strong>
                    </div>
                    <div class="text-xs font-mono text-accent">
                      {acc.phone_number ? (
                        <MaskedPhone value={`+${acc.phone_number}`} />
                      ) : (
                        'No phone linked'
                      )}
                    </div>
                  </div>
                </div>

                <div class="flex items-center justify-between text-xs py-2 border-y border-border mb-4">
                  <span class="text-text-muted">Connection:</span>
                  <span class={['pill', getAccountStatusState(acc.status).toLowerCase()]}>
                    <span
                      class={[
                        'status-dot mr-1',
                        getAccountStatusState(acc.status) === 'Connected' ? 'online' : 'offline'
                      ]}
                    />
                    {getAccountStatusState(acc.status)}
                  </span>
                </div>

                <Show when={getAccountStatusError(acc.status)}>
                  <p class="text-xs text-text-muted mt-0 mb-4 wrap-anywhere">
                    <TextWithMaskedPhones text={getAccountStatusError(acc.status) ?? ''} />
                  </p>
                </Show>

                <FullHistorySyncPanel
                  accountId={acc.account_id}
                  connected={getAccountStatusState(acc.status) === 'Connected'}
                />

                {/* Primary Action Buttons */}
                <div class="flex flex-wrap gap-2 pt-1">
                  <Show
                    when={!acc.is_active}
                    fallback={
                      <button
                        style={{
                          border: '1px solid var(--color-accent)',
                          background: 'transparent',
                          color: 'var(--color-accent)',
                          'box-shadow': 'none'
                        }}
                        class="h-8 px-3 leading-(--text-xs--line-height) flex-1 justify-center select-none"
                        disabled
                      >
                        <Check size={13} class="text-accent" />
                        <span>Active</span>
                      </button>
                    }
                  >
                    <button
                      style={{ 'box-shadow': 'none' }}
                      class="btn-secondary leading-(--text-xs--line-height) flex-1"
                      onClick={() => setActiveAccount(acc.account_id)}
                    >
                      Set active
                    </button>
                  </Show>

                  <Show when={getAccountStatusState(acc.status) !== 'Connected'}>
                    <button
                      class="btn-accent leading-(--text-xs--line-height)"
                      title="Scan QR code"
                      onClick={() => setActiveModal({ type: 'qr', accountId: acc.account_id })}
                    >
                      <QrCode size={13} />
                      <span>QR code</span>
                    </button>

                    <button
                      class="btn-secondary leading-(--text-xs--line-height)"
                      title="Pair with phone code"
                      onClick={() =>
                        setActiveModal({ type: 'pair_phone', accountId: acc.account_id })
                      }
                    >
                      <KeyRound size={13} />
                      <span>Pair phone</span>
                    </button>
                  </Show>

                  <button
                    class="token-chip-btn"
                    title="Send direct message"
                    onClick={() =>
                      setActiveModal({
                        type: 'direct_message',
                        accountId: acc.account_id
                      })
                    }
                  >
                    <Send size={13} />
                  </button>

                  <button
                    class="token-chip-btn"
                    title="Reset pairing"
                    onClick={async () => {
                      if (acc.phone_number) {
                        confirmPairingReset(acc.account_id);
                        return;
                      }
                      try {
                        const { reset, error } = await resetPairing(acc.account_id, true);
                        if (error) showToast(error, 'error');
                        else if (!reset) confirmPairingReset(acc.account_id);
                        else setActiveModal({ type: 'qr', accountId: acc.account_id });
                      } catch (e: unknown) {
                        const msg = e instanceof Error ? e.message : String(e);
                        showToast(`Could not reset the pairing: ${msg}`, 'error');
                      }
                    }}
                  >
                    <RotateCcw size={13} />
                  </button>

                  <button
                    class="token-chip-btn"
                    title="Rename account"
                    onClick={() =>
                      setActiveModal({
                        type: 'rename_account',
                        accountId: acc.account_id,
                        currentName: acc.account_id
                      })
                    }
                  >
                    <Pencil size={13} />
                  </button>

                  <button
                    class="token-chip-btn"
                    title="Remove account"
                    onClick={() =>
                      setActiveModal({
                        type: 'confirm',
                        title: 'Remove WhatsApp account',
                        message: `Remove account '${acc.account_id}'? This deletes its local authentication keys and closes the connection.`,
                        onConfirm: () => removeAccount(acc.account_id)
                      })
                    }
                  >
                    <Trash2 size={13} />
                  </button>
                </div>
              </div>
            )}
          </For>
        </Show>
      </div>
    </div>
  );
}
