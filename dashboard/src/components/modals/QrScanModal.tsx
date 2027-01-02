import { createSignal, onSettled, Show } from 'solid-js';
import {
  showToast,
  fetchAccounts,
  setActiveModal,
  accounts,
  setLinkHistoryDays,
  resetPairing,
  confirmPairingReset
} from '../store';
import { Smartphone, QrCode, RefreshCw, RotateCcw, History } from '../../icons';
import LinkHistoryField, { historyLength } from '../LinkHistoryField';
import { MaskedPhone, TextWithMaskedPhones } from '../MaskedPhone';

export default function QrScanModal(props: {
  accountId: string;
  onClose: () => void;
  onSwitchToPhone: () => void;
}) {
  const [qrData, setQrData] = createSignal<{
    svg_qr?: string;
    status?: string;
    /** The linked number: there is no code to show while it is linked. */
    phone_number?: string | null;
    /** Why the account can't connect. */
    error?: string | null;
  } | null>(null);
  /** The account gets a new code only when asked: a reset deletes the login it has. */
  const needsReset = () => !!(qrData()?.phone_number || qrData()?.error);
  /** WhatsApp ended the session: only a new link or a restart connects the account again. */
  const hasEnded = () => qrData()?.status === 'Disconnected';
  /** The number was linked with a code from this window and connects for the first time. */
  const [justLinked, setJustLinked] = createSignal(false);
  const QR_TIMEOUT_SECS = 30;
  const [qrCountdown, setQrCountdown] = createSignal(QR_TIMEOUT_SECS);
  const [isQrRotating, setIsQrRotating] = createSignal(false);
  let qrPollTimer: number | undefined;
  let qrCountdownTimer: number | undefined;
  let lastSeenQr = '';

  const cleanSvg = (raw?: string) => {
    if (!raw) return '';
    return raw
      .replace(/<\?xml[\s\S]*?\?>/i, '')
      .replace(/\s+width="[^"]*"/i, ' width="100%"')
      .replace(/\s+height="[^"]*"/i, ' height="100%"');
  };

  const stopQrTimers = () => {
    clearInterval(qrPollTimer);
    clearInterval(qrCountdownTimer);
  };

  /** Gets a new code, unless the number was linked with the old one in the meantime. */
  const triggerQrRotation = async (accId: string, manual = false) => {
    setIsQrRotating(true);
    setQrCountdown(QR_TIMEOUT_SECS);
    try {
      const { reset, error } = await resetPairing(accId, true);
      if (error) {
        if (!manual) stopQrTimers();
        showToast(error, 'error');
      } else if (manual && !reset) {
        confirmPairingReset(accId);
      } else if (manual) {
        showToast('Pairing session reset. Generating a new QR code…', 'info');
      }
      const res = await fetch(`/api/accounts/${encodeURIComponent(accId)}/qr`);
      if (res.ok) {
        const data = await res.json();
        setJustLinked(!!data?.phone_number && lastSeenQr !== '');
        setQrData(data);
        if (data?.svg_qr) lastSeenQr = data.svg_qr;
      }
    } catch {}
    setTimeout(() => setIsQrRotating(false), 500);
  };

  const linkDays = () =>
    accounts().find((a) => a.account_id === props.accountId)?.link_history_days ?? 365;
  const [savingDays, setSavingDays] = createSignal(false);
  /** A new period restarts pairing, so the QR shown next carries it. */
  const changeLinkDays = async (days: number) => {
    if (days === linkDays()) return;
    setSavingDays(true);
    setIsQrRotating(true);
    try {
      await setLinkHistoryDays(props.accountId, days);
      setQrCountdown(QR_TIMEOUT_SECS);
      showToast(`The new QR code asks for ${historyLength(days)} of history`, 'success');
      if (needsReset()) setIsQrRotating(false);
    } catch (e: unknown) {
      setIsQrRotating(false);
      showToast(e instanceof Error ? e.message : String(e), 'error');
    } finally {
      setSavingDays(false);
    }
  };

  const startQrPolling = (accId: string) => {
    stopQrTimers();
    setQrCountdown(QR_TIMEOUT_SECS);
    setIsQrRotating(false);
    lastSeenQr = '';

    const poll = async () => {
      try {
        const res = await fetch(`/api/accounts/${encodeURIComponent(accId)}/qr`);
        if (res.ok) {
          const data = await res.json();
          if (data?.status === 'Connected') {
            stopQrTimers();
            showToast(`Account '${accId}' connected`, 'success');
            await fetchAccounts();
            setActiveModal(null);
            return;
          }
          if (data?.svg_qr && data.svg_qr !== lastSeenQr) {
            lastSeenQr = data.svg_qr;
            setQrData(data);
            setQrCountdown(QR_TIMEOUT_SECS);
            setIsQrRotating(false);
          } else if (data?.status) {
            setJustLinked(!!data.phone_number && lastSeenQr !== '');
            setQrData(data);
          }
        }
      } catch {}
    };

    poll();
    qrPollTimer = window.setInterval(poll, 2000);
    qrCountdownTimer = window.setInterval(() => {
      setQrCountdown((prev) => {
        if (needsReset()) return QR_TIMEOUT_SECS;
        if (prev <= 1) {
          triggerQrRotation(accId, false);
          return QR_TIMEOUT_SECS;
        }
        return prev - 1;
      });
    }, 1000);
  };

  onSettled(() => {
    startQrPolling(props.accountId);
    return () => {
      stopQrTimers();
    };
  });

  return (
    <div class="space-y-4">
      <div class="bg-panel border border-border-light rounded-xl p-3 px-4 text-xs text-text-muted">
        <div class="flex items-center gap-2 text-text-main font-semibold mb-1.5">
          <Smartphone size={14} class="text-accent" />
          <span>To link WhatsApp on this account:</span>
        </div>
        <ol class="list-decimal list-inside space-y-1 text-[11.5px] leading-relaxed">
          <li>
            Open <strong>WhatsApp</strong> on your mobile phone
          </li>
          <li>
            Tap <strong>Settings &rarr; Linked Devices &rarr; Link a Device</strong>
          </li>
          <li>Point your phone camera to scan the QR code below</li>
        </ol>
      </div>

      <section
        class="bg-panel border border-border-light rounded-xl p-3 px-4 space-y-2"
        aria-labelledby="qr-link-history"
      >
        <div class="flex items-center gap-2 text-xs font-semibold text-text-main">
          <History size={14} class="text-accent" />
          <h3 id="qr-link-history" class="m-0 text-xs font-semibold">
            History to load when linking
          </h3>
        </div>
        <LinkHistoryField days={linkDays()} onChange={changeLinkDays} disabled={savingDays()} />
      </section>

      <div class="bg-panel p-6 rounded-2xl border border-border-light flex flex-col items-center justify-center min-h-[340px]">
        <Show
          when={!needsReset()}
          fallback={
            <div class="flex flex-col items-center gap-3 text-center text-xs text-text-muted max-w-[360px]">
              <div class="w-12 h-12 rounded-full bg-surface border border-border-light flex items-center justify-center text-accent">
                <Smartphone size={24} />
              </div>
              <Show
                when={qrData()?.error}
                fallback={
                  <>
                    <span class="font-medium text-text-main">
                      Linked to <MaskedPhone value={`+${qrData()?.phone_number}`} />
                      {justLinked() && !hasEnded() ? ', connecting…' : ', but offline'}
                    </span>
                    <p class="m-0 leading-relaxed">
                      {hasEnded()
                        ? 'WhatsApp ended the session, and Wasche does not connect again by itself. '
                        : 'Wasche keeps trying to connect, and this window closes when it does. '}
                      If you removed the device in WhatsApp on the phone, link it again with a new
                      code.
                      {hasEnded() && ' Otherwise, restart Wasche.'}
                    </p>
                  </>
                }
              >
                <span class="font-medium text-text-main">This account can't connect</span>
                <p class="m-0 leading-relaxed wrap-anywhere">
                  <TextWithMaskedPhones text={qrData()?.error ?? ''} />
                </p>
              </Show>
              <button
                type="button"
                class="btn-accent leading-(--text-xs--line-height)"
                onClick={() => {
                  if (qrData()?.phone_number) confirmPairingReset(props.accountId);
                  else triggerQrRotation(props.accountId, true);
                }}
                disabled={isQrRotating()}
              >
                <QrCode size={13} />
                <span>Get a new QR code</span>
              </button>
            </div>
          }
        >
          <Show
            when={qrData()?.svg_qr}
            fallback={
              <div class="flex items-center gap-2 px-3 py-1 rounded-full bg-card border border-border-light text-xs mb-4 select-none">
                <span class="w-2 h-2 rounded-full bg-warning animate-pulse" />
                <span class="text-text-muted">
                  {qrData()?.status === 'Connecting'
                    ? 'Connecting to WhatsApp…'
                    : 'Starting pairing session…'}
                </span>
              </div>
            }
          >
            <div class="flex items-center gap-2 px-3 py-1 rounded-full bg-card border border-border-light text-xs mb-4 select-none">
              <span
                class={[
                  'w-2 h-2 rounded-full transition-colors',
                  qrCountdown() <= 5 ? 'bg-warning animate-ping' : 'bg-accent'
                ]}
              />
              <span class="text-text-muted">New code in</span>
              <span
                class={[
                  'font-bold tabular-nums',
                  qrCountdown() <= 5 ? 'text-warning' : 'text-text-main'
                ]}
              >
                {qrCountdown()}s
              </span>
            </div>
          </Show>

          <Show
            when={qrData()?.svg_qr}
            fallback={
              <div class="py-12 flex flex-col items-center justify-center gap-3 text-xs text-text-muted">
                <div class="w-12 h-12 rounded-full bg-surface border border-border-light flex items-center justify-center text-accent">
                  <QrCode size={24} />
                </div>
                <span class="font-medium text-text-main">
                  {qrData()?.status === 'Connecting'
                    ? 'Connecting to WhatsApp'
                    : 'Waiting for a pairing session'}
                </span>
                <span class="text-[11px] text-text-muted">
                  {qrData()?.status === 'Connecting' ? 'Requesting QR code' : 'Generating QR code'}
                </span>
              </div>
            }
          >
            <div
              class="relative bg-white p-5 w-[268px] h-[268px] mx-auto flex items-center justify-center overflow-hidden"
              style={{
                'border-radius': '24px',
                'box-shadow': '0 12px 36px rgba(0, 0, 0, 0.45)',
                '-webkit-mask-image': '-webkit-radial-gradient(white, black)'
              }}
            >
              <div
                class={[
                  'qr-display-box w-full h-full flex items-center justify-center transition-opacity duration-200',
                  isQrRotating() ? 'opacity-20' : 'opacity-100'
                ]}
                // eslint-disable-next-line solid/no-innerhtml -- QR SVG generated by the local daemon, cleaned by cleanSvg
                innerHTML={cleanSvg(qrData()?.svg_qr)}
              />

              <Show when={isQrRotating()}>
                <div
                  class="absolute inset-0 flex flex-col items-center justify-center bg-white/92 gap-2.5 z-10"
                  style={{ 'border-radius': '24px' }}
                >
                  <div class="w-10 h-10 rounded-full bg-panel flex items-center justify-center shadow-md">
                    <RefreshCw size={20} class="text-accent animate-spin" />
                  </div>
                  <span class="text-xs font-bold text-panel tracking-tight">
                    Refreshing QR code…
                  </span>
                </div>
              </Show>
            </div>

            <div class="w-[268px] h-1.5 bg-surface rounded-full overflow-hidden mt-4 border border-border-light/50">
              <div
                class={[
                  'h-full transition-all duration-1000 ease-linear rounded-full',
                  qrCountdown() <= 5 ? 'bg-warning' : 'bg-accent'
                ]}
                style={{ width: `${(qrCountdown() / QR_TIMEOUT_SECS) * 100}%` }}
              />
            </div>
          </Show>
        </Show>
      </div>

      <div class="flex items-center justify-between text-xs pt-1">
        <Show when={!needsReset()} fallback={<span />}>
          <button
            type="button"
            class="btn-secondary leading-(--text-xs--line-height)"
            onClick={() => triggerQrRotation(props.accountId, true)}
            disabled={isQrRotating()}
          >
            <RotateCcw size={13} class={isQrRotating() ? 'animate-spin' : ''} />
            <span>Reset QR</span>
          </button>
        </Show>

        <button
          type="button"
          style={{ border: 'none', background: 'transparent' }}
          class="leading-(--text-xs--line-height) hover:underline p-0"
          onClick={() => props.onSwitchToPhone()}
        >
          <span>Pair with phone number instead</span>
          <span>&rarr;</span>
        </button>
      </div>
    </div>
  );
}
