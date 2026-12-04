import { createSignal, For, Match, Show, Switch, type Component } from 'solid-js';
import { Popover } from '@kobalte/core/popover';
import { dynamic } from '@solidjs/web';
import { AlertCircle, Check, CheckCheck, Clock, RefreshCw, X } from '../../icons';
import { fetchMessageReceipts, type ChatRef } from '../store';
import type {
  ChatMessage,
  MessageReceiptInfo,
  MessageReceipts,
  MessageStatus,
  ReceiptMember
} from '../types';
import { MaskedPhone } from '../MaskedPhone';
import { phoneLabel, whenLabel } from './format';

const STATUS_LABEL: Record<MessageStatus, string> = {
  pending: 'Sending',
  sent: 'Sent',
  delivered: 'Delivered',
  read: 'Read',
  played: 'Played',
  error: 'Not sent'
};

/**
 * Grey ticks are lighter than the bubble's time so they keep 3:1 on the green bubble; read and
 * played are WhatsApp's blue.
 */
const STATUS_ICON: Record<
  MessageStatus,
  { icon: Component<{ size?: number; class?: string }>; tone: string }
> = {
  pending: { icon: Clock, tone: 'text-[#aebac1]' },
  sent: { icon: Check, tone: 'text-[#aebac1]' },
  delivered: { icon: CheckCheck, tone: 'text-[#aebac1]' },
  read: { icon: CheckCheck, tone: 'text-info' },
  played: { icon: CheckCheck, tone: 'text-info' },
  error: { icon: AlertCircle, tone: 'text-[#ff7a87]' }
};

/** "Read by 12 of 486", else how many got it, for the tooltip and the popover heading. */
function receiptsSummary(r: MessageReceipts | null | undefined): string | null {
  if (!r) return null;
  const of = r.total !== null ? ` of ${r.total}` : '';
  if (r.read > 0) return `Read by ${r.read}${of}`;
  if (r.delivered > 0) return `Delivered to ${r.delivered}${of}`;
  return null;
}

/** The icon of `status`. It swaps in place: a bubble on screen goes from the clock to the ticks. */
function StatusIcon(props: { status: MessageStatus }) {
  const Icon = dynamic(() => STATUS_ICON[props.status].icon);
  return (
    <Icon
      size={props.status === 'pending' || props.status === 'error' ? 12 : 14}
      class={`shrink-0 ${STATUS_ICON[props.status].tone}`}
    />
  );
}

/**
 * The status ticks of one of your messages: nothing while unknown. In groups they open Message
 * info, who got, read and played it.
 */
export default function MessageTicks(props: {
  m: ChatMessage;
  state: Pick<ChatMessage, 'status' | 'receipts'>;
  chat: ChatRef;
  group: boolean;
}) {
  return (
    <Show when={props.state.status}>
      {(status) => {
        const label = () => STATUS_LABEL[status()];
        const tip = () => {
          const summary = receiptsSummary(props.state.receipts);
          return summary ? `${label()}. ${summary}` : label();
        };
        return (
          <Show
            when={props.group}
            fallback={
              <span role="img" aria-label={label()} title={label()} class="inline-flex">
                <StatusIcon status={status()} />
              </span>
            }
          >
            <MessageInfo
              m={props.m}
              chat={props.chat}
              status={status()}
              tip={tip()}
              receipts={props.state.receipts ?? null}
            />
          </Show>
        );
      }}
    </Show>
  );
}

type InfoState =
  | { status: 'loading' }
  | { status: 'error'; message: string }
  | { status: 'loaded'; info: MessageReceiptInfo };

/** Ms since epoch, newest first. */
const byNewest =
  (key: 'read_ms' | 'played_ms' | 'delivered_ms') => (a: ReceiptMember, b: ReceiptMember) =>
    (b[key] ?? 0) - (a[key] ?? 0);

function MessageInfo(props: {
  m: ChatMessage;
  chat: ChatRef;
  status: MessageStatus;
  tip: string;
  receipts: MessageReceipts | null;
}) {
  const [open, setOpen] = createSignal(false);
  const [state, setState] = createSignal<InfoState>({ status: 'loading' });
  /** Answers of an earlier opening are dropped. */
  let request = 0;
  const load = async () => {
    const id = ++request;
    setState({ status: 'loading' });
    try {
      const info = await fetchMessageReceipts(props.chat, props.m.message_id);
      if (id === request) setState({ status: 'loaded', info });
    } catch (e: unknown) {
      if (id === request)
        setState({ status: 'error', message: e instanceof Error ? e.message : String(e) });
    }
  };
  const errorMessage = () => {
    const s = state();
    return s.status === 'error' ? s.message : null;
  };
  const media = () => props.m.kind === 'audio' || props.m.kind === 'video';

  /** Each member once: under Played (voice and video), else Read, else Delivered. */
  const sections = () => {
    const s = state();
    if (s.status !== 'loaded') return null;
    const played: ReceiptMember[] = [];
    const read: ReceiptMember[] = [];
    const delivered: ReceiptMember[] = [];
    for (const m of s.info.members) {
      if (media() && m.played_ms !== null) played.push(m);
      else if (m.read_ms !== null || m.played_ms !== null) read.push(m);
      else if (m.delivered_ms !== null) delivered.push(m);
    }
    return {
      total: s.info.total,
      played: played.sort(byNewest('played_ms')),
      read: read.sort(byNewest('read_ms')),
      delivered: delivered.sort(byNewest('delivered_ms'))
    };
  };

  return (
    <Popover
      open={open()}
      onOpenChange={(next) => {
        setOpen(next);
        if (next) load();
      }}
      placement="top-end"
      gutter={6}
      // Modal: focus moves in and is kept there, and Escape or Close puts it back on the ticks.
      modal
    >
      <Popover.Trigger
        class="inline-flex items-center -m-1 p-1! border-none! bg-transparent! rounded-md! cursor-pointer hover:bg-white/10! outline-none focus-visible:ring-2 focus-visible:ring-accent/70"
        aria-label={`${props.tip}. Message info`}
        title={props.tip}
      >
        <StatusIcon status={props.status} />
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Content class="z-50 w-72 max-w-[calc(100vw-24px)] rounded-xl border border-[#2a3942] bg-[#182229] shadow-dropdown outline-none animate-popover">
          <div class="flex items-center gap-2 pl-3.5 pr-1.5 h-10 border-b border-border">
            <Popover.Title class="flex-1 min-w-0 truncate text-[13px] font-semibold text-text-main">
              Message info
            </Popover.Title>
            <Popover.CloseButton
              aria-label="Close message info"
              class="w-7 h-7 p-0! rounded-md! flex items-center justify-center border-none! bg-transparent! text-text-muted! hover:text-text-main! hover:bg-[#2a3942]! cursor-pointer outline-none focus-visible:ring-2 focus-visible:ring-accent/70"
            >
              <X size={14} />
            </Popover.CloseButton>
          </div>
          <div class="max-h-80 overflow-y-auto px-3.5 py-2.5 text-xs">
            <Switch>
              <Match when={state().status === 'loading'}>
                <p role="status" class="py-2 text-text-muted">
                  Loading who got this message…
                </p>
              </Match>
              <Match when={errorMessage()}>
                {(message) => (
                  <div role="alert" class="space-y-2 py-1">
                    <p class="text-[#ff7a87] leading-relaxed">
                      Could not load message info: {message()}
                    </p>
                    <button
                      type="button"
                      class="btn-secondary h-7! px-2.5! text-xs! font-medium rounded-md cursor-pointer inline-flex items-center gap-1.5"
                      onClick={load}
                    >
                      <RefreshCw size={12} />
                      Retry
                    </button>
                  </div>
                )}
              </Match>
              <Match when={sections()}>
                {(s) => (
                  <Show
                    when={s().played.length + s().read.length + s().delivered.length > 0}
                    fallback={
                      <p class="py-2 text-text-muted leading-relaxed">
                        No receipts yet. Members show here as their phones get and read the message.
                      </p>
                    }
                  >
                    <div class="space-y-3">
                      <Show when={media()}>
                        <ReceiptSection
                          title="Played by"
                          members={s().played}
                          time="played_ms"
                          total={s().total}
                        />
                      </Show>
                      <ReceiptSection
                        title="Read by"
                        members={s().read}
                        time="read_ms"
                        total={s().total}
                      />
                      <ReceiptSection
                        title="Delivered to"
                        members={s().delivered}
                        time="delivered_ms"
                        total={s().total}
                      />
                    </div>
                  </Show>
                )}
              </Match>
            </Switch>
          </div>
        </Popover.Content>
      </Popover.Portal>
    </Popover>
  );
}

function ReceiptSection(props: {
  title: string;
  members: ReceiptMember[];
  time: 'read_ms' | 'played_ms' | 'delivered_ms';
  total: number | null;
}) {
  return (
    <section>
      <h4 class="flex items-baseline gap-1.5 mb-1 text-[11px] font-semibold text-text-muted">
        {props.title}
        <span class="tabular-nums font-normal">
          {props.members.length}
          {props.total !== null ? ` of ${props.total}` : ''}
        </span>
      </h4>
      <Show
        when={props.members.length > 0}
        fallback={<p class="text-[11px] text-text-muted">No one yet.</p>}
      >
        <ul class="space-y-1">
          <For each={props.members}>
            {(member) => (
              <li class="flex items-center gap-2 min-w-0 leading-4">
                <span class="flex-1 min-w-0 truncate text-text-main">
                  <Show
                    when={member.name}
                    fallback={
                      <Show when={member.phone} fallback={member.jid.split('@')[0]}>
                        {(phone) => <MaskedPhone value={phoneLabel(phone())} />}
                      </Show>
                    }
                  >
                    {member.name}
                  </Show>
                </span>
                <Show when={member[props.time]}>
                  {(ms) => (
                    <time
                      datetime={new Date(ms()).toISOString()}
                      class="shrink-0 tabular-nums text-[11px] text-text-muted"
                    >
                      {whenLabel(ms() / 1000)}
                    </time>
                  )}
                </Show>
              </li>
            )}
          </For>
        </ul>
      </Show>
    </section>
  );
}
