import { createSignal } from 'solid-js';
import { setActiveModal, fetchAccounts, showToast } from '../store';
import LinkHistoryField from '../LinkHistoryField';
import { phoneText } from '../MaskedPhone';

export default function AddAccountModal(props: { onClose: () => void }) {
  const [newAccountId, setNewAccountId] = createSignal('');
  const [newAccountPhone, setNewAccountPhone] = createSignal('');
  const [historyDays, setHistoryDays] = createSignal(365);

  const handleSubmit = async () => {
    const id = newAccountId().trim();
    if (!id) {
      showToast('Enter an account identifier', 'error');
      return;
    }
    try {
      const res = await fetch('/api/accounts/add', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          account_id: id,
          phone: newAccountPhone().trim() || undefined,
          link_history_days: historyDays()
        })
      });
      const data = await res.json();
      if (data.success) {
        showToast(
          data.reused_login
            ? `Account '${id}' uses the login kept in its folder: ${phoneText(`+${data.phone_number}`)}`
            : `Account '${id}' registered`,
          'success'
        );
        await fetchAccounts();
        if (data.reused_login) {
          setActiveModal(null);
        } else if (newAccountPhone().trim()) {
          setActiveModal({ type: 'pair_phone', accountId: id });
        } else {
          setActiveModal({ type: 'qr', accountId: id });
        }
      } else {
        showToast(data.error || 'Could not add the account', 'error');
      }
    } catch (e: unknown) {
      const msg = e instanceof Error ? e.message : String(e);
      showToast(`Could not reach Wasche: ${msg}`, 'error');
    }
  };

  return (
    <div class="space-y-4">
      <p class="text-xs text-text-muted">
        Enter a unique identifier for this WhatsApp connection (e.g. <code>sales</code>,{' '}
        <code>support</code>).
      </p>
      <div>
        <label class="block text-xs font-semibold text-text-muted mb-1.5">Account identifier</label>
        <input
          type="text"
          class="w-full bg-panel border border-border-light rounded-xl px-3.5 py-2.5 text-sm text-text-main focus:outline-none focus:border-accent"
          placeholder="e.g. sales-team"
          value={newAccountId()}
          onInput={(e) => setNewAccountId(e.currentTarget.value)}
        />
      </div>
      <div>
        <label class="block text-xs font-semibold text-text-muted mb-1.5">
          Phone number (optional)
        </label>
        <input
          type="text"
          class="w-full bg-panel border border-border-light rounded-xl px-3.5 py-2.5 text-sm text-text-main focus:outline-none focus:border-accent"
          placeholder="+62 812-3456-7890 (or leave empty for QR)"
          value={newAccountPhone()}
          onInput={(e) => setNewAccountPhone(e.currentTarget.value)}
        />
      </div>
      <fieldset class="m-0 p-0 border-0 min-w-0">
        <legend class="block text-xs font-semibold text-text-muted mb-1.5">
          History to load when linking
        </legend>
        <LinkHistoryField days={historyDays()} onChange={setHistoryDays} />
      </fieldset>
      <div class="flex items-center justify-end gap-2.5 pt-4 border-t border-border">
        <button class="btn-cancel leading-(--text-xs--line-height)" onClick={() => props.onClose()}>
          Cancel
        </button>
        <button class="btn-accent leading-(--text-xs--line-height)" onClick={handleSubmit}>
          Continue to pair
        </button>
      </div>
    </div>
  );
}
