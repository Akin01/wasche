import { createSignal, Show } from 'solid-js';
import { accounts, setLinkHistoryDays, showToast } from '../store';
import LinkHistoryField from '../LinkHistoryField';

export default function PairPhoneModal(props: { accountId: string; onClose: () => void }) {
  const [pairCode, setPairCode] = createSignal<string | null>(null);
  const [pairPhoneInput, setPairPhoneInput] = createSignal('');
  const [savingDays, setSavingDays] = createSignal(false);
  const linkDays = () =>
    accounts().find((a) => a.account_id === props.accountId)?.link_history_days ?? 365;
  /** A new period restarts pairing, so it is set before a code is requested. */
  const changeLinkDays = async (days: number) => {
    if (days === linkDays()) return;
    setSavingDays(true);
    try {
      await setLinkHistoryDays(props.accountId, days);
    } catch (e: unknown) {
      showToast(e instanceof Error ? e.message : String(e), 'error');
    } finally {
      setSavingDays(false);
    }
  };

  const handleRequestCode = async () => {
    const phone = pairPhoneInput().trim();
    if (!phone) {
      showToast('Enter a phone number', 'error');
      return;
    }
    try {
      const res = await fetch(`/api/accounts/${encodeURIComponent(props.accountId)}/pair-phone`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ phone })
      });
      const data = await res.json();
      if (data.pairing_code) {
        setPairCode(data.pairing_code);
        showToast('Pairing code generated', 'success');
      } else {
        showToast(data.error || 'Could not request a pairing code', 'error');
      }
    } catch (e: unknown) {
      const msg = e instanceof Error ? e.message : String(e);
      showToast(`Could not reach Wasche: ${msg}`, 'error');
    }
  };

  return (
    <div class="space-y-4">
      <p class="text-xs text-text-muted">
        Enter your phone number (with country code) to receive an 8-character pairing code on your
        phone.
      </p>
      <div>
        <label class="block text-xs font-semibold text-text-muted mb-1.5">Phone number</label>
        <input
          type="text"
          class="w-full bg-panel border border-border-light rounded-xl px-3.5 py-2.5 text-sm text-text-main focus:outline-none focus:border-accent"
          placeholder="e.g. 628123456789"
          value={pairPhoneInput()}
          onInput={(e) => setPairPhoneInput(e.currentTarget.value)}
        />
      </div>
      <fieldset class="m-0 p-0 border-0 min-w-0">
        <legend class="block text-xs font-semibold text-text-muted mb-1.5">
          History to load when linking
        </legend>
        <LinkHistoryField
          days={linkDays()}
          onChange={changeLinkDays}
          disabled={savingDays() || pairCode() !== null}
        />
      </fieldset>

      <Show when={pairCode()}>
        <div class="p-4 bg-panel rounded-xl border border-accent text-center space-y-1">
          <span class="text-xs text-text-muted block">Pairing code</span>
          <strong class="text-2xl font-mono text-accent tracking-widest block">{pairCode()}</strong>
          <span class="text-[11px] text-text-muted block">
            Enter this 8-digit code on your WhatsApp notification.
          </span>
        </div>
      </Show>

      <div class="flex items-center justify-end gap-2.5 pt-4 border-t border-border">
        <button class="btn-cancel leading-(--text-xs--line-height)" onClick={() => props.onClose()}>
          Cancel
        </button>
        <button
          class="btn-accent leading-(--text-xs--line-height)"
          onClick={handleRequestCode}
          disabled={savingDays()}
        >
          Request pairing code
        </button>
      </div>
    </div>
  );
}
