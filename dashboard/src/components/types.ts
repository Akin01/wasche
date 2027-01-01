export interface AccountStatusDetails {
  phone_number?: string;
  push_name?: string;
  /** Why the account is `Failed`. */
  error?: string;
}

export interface AccountStatusObject {
  state: string;
  details?: AccountStatusDetails;
}

export type AccountStatus = string | AccountStatusObject;

export function getAccountStatusState(status: AccountStatus | undefined): string {
  if (typeof status === 'string') return status;
  if (
    status &&
    typeof status === 'object' &&
    'state' in status &&
    typeof status.state === 'string'
  ) {
    return status.state;
  }
  return 'Disconnected';
}

/** Why an account failed; '' when it did not. */
export function getAccountStatusError(status: AccountStatus | undefined): string {
  return typeof status === 'object' ? (status.details?.error ?? '') : '';
}

export interface Account {
  account_id: string;
  status: AccountStatus;
  is_active: boolean;
  phone_number?: string | null;
  push_name?: string | null;
  /** Days of history the phone is asked for when this number is linked. */
  link_history_days?: number;
  /** The history the phone is sending, or sent last. */
  history_sync?: HistorySyncRun | null;
}

/** History a phone sends in parts: right after linking, or after a full history sync request. */
export interface HistorySyncRun {
  started_ms: number;
  last_ms: number;
  parts: number;
  /** New messages stored. */
  messages: number;
  /** Percent sent, as the phone reported it; phones do not always report it. */
  progress: number | null;
  /** `quiet`: nothing new for 3 minutes without reaching 100%. */
  state: 'receiving' | 'done' | 'quiet';
}

/** A full history sync request to an account's phone and what came of it. */
export interface FullHistorySync {
  account_id: string;
  request_id: string;
  requested_ms: number;
  from: number | null;
  days: number | null;
  state: 'pending' | 'answered' | 'no_answer';
  response:
    | 'success'
    | 'time_expired'
    | 'declined'
    | 'generic_error'
    | 'not_business'
    | 'hosted_device_not_connected'
    | 'hosted_device_login_time_not_set'
    | 'multi_provider_not_configured'
    | 'unknown'
    | null;
  answered_ms: number | null;
  messages_received: number;
  last_received_ms: number | null;
  /** The state in plain words. */
  message: string;
}
export interface Campaign {
  id: number;
  name: string;
  template_body: string;
  attachment_path?: string | null;
  status: string;
  total_count: number;
  sent_count: number;
  failed_count: number;
  total_sent_all_runs?: number | null;
  min_delay_secs: number;
  max_delay_secs: number;
  account_id: string;
  created_at: number;
  updated_at: number;
  /** Recipients added after the campaign already had targets, not sent to yet. */
  new_count?: number;
}

export interface AttachmentInfo {
  file_name: string;
  file_size: number;
  mime_type: string;
  url: string;
  thumbnail_url?: string | null;
  send_as?: 'media' | 'document';
}
export interface Recipient {
  id: number;
  campaign_id: number;
  jid: string;
  phone_number: string;
  display_name?: string | null;
  custom_fields_json?: string | null;
  status: string;
  error_reason?: string | null;
  scheduled_at?: number | null;
  sent_at?: number | null;
  /** Added after the campaign already had targets; cleared once a run sends to it. */
  is_new?: boolean;
}

export interface CampaignRun {
  id: number;
  campaign_id: number;
  run_number: number;
  status: string;
  total_count: number;
  sent_count: number;
  failed_count: number;
  started_at: number;
  completed_at?: number | null;
}

export interface DeliveryLog {
  id: number;
  campaign_id: number;
  run_id: number;
  recipient_id: number;
  jid: string;
  phone_number: string;
  display_name?: string | null;
  status: string;
  error_reason?: string | null;
  message_id?: string | null;
  sender_account?: string | null;
  timestamp: number;
}

export interface CampaignDetails {
  campaign: Campaign;
  recent_recipients?: Recipient[];
  runs?: CampaignRun[];
  recent_logs?: DeliveryLog[];
}

export interface Contact {
  id?: string;
  jid: string;
  phone_number?: string | null;
  first_name?: string | null;
  full_name?: string | null;
  push_name?: string | null;
  business_name?: string | null;
  avatar_url?: string | null;
  groups?: GroupTag[];
}

export interface GroupTag {
  id: number;
  name: string;
  /** Chosen `#rrggbb`; absent means the automatic color from the id. */
  color?: string | null;
}

export interface ContactGroup {
  id: number;
  name: string;
  description?: string | null;
  color?: string | null;
  member_count: number;
  created_at: number;
  updated_at: number;
}

export interface ImportInvalidRow {
  row: number;
  phone: string;
  reason: string;
}

export type GroupChatRole = 'member' | 'admin' | 'superadmin';

/** A chat's kind: a WhatsApp group (`…@g.us`) or a one-to-one chat with a person. */
export type ChatKind = 'group' | 'personal';

/** A WhatsApp group chat one linked number takes part in (not a contacts "group"). */
export interface GroupChat {
  kind: 'group';
  account_id: string;
  jid: string;
  subject: string | null;
  participant_count: number | null;
  /** Community parent. */
  is_parent: boolean;
  /** Community sub-group: its parent's JID. */
  parent_jid: string | null;
  subgroup_kind: 'regular' | 'announcement' | 'general' | null;
  /** Null until the metadata was fetched. */
  self_role: GroupChatRole | null;
  is_announcement: boolean;
  avatar_url: string | null;
  /** Unix seconds; set once the number no longer participates. */
  left_at: number | null;
  /** Unix ms of the newest stored message. */
  last_message_at: number | null;
  message_count: number;
  updated_at: number;
  /** Incoming stored messages newer than `read_upto_ms`. Absent from older daemons. */
  unread_count?: number;
  /** Marked unread here or on the phone. */
  marked_unread?: boolean;
  /** The read point: incoming messages after it are unread. */
  read_upto_ms?: number | null;
}

export interface GroupParticipant {
  /** Phone-number JID when resolvable, else the LID. */
  jid: string;
  phone_number: string | null;
  role: GroupChatRole;
  display_name: string | null;
  is_self: boolean;
}

/** Why a chat's composer is locked. Personal chats only ever report `offline`. */
export type ChatSendBlockReason = 'offline' | 'left' | 'not_participant' | 'announcement_only';

export interface GroupChatDetail extends GroupChat {
  description: string | null;
  description_owner: string | null;
  description_owner_name: string | null;
  /** Unix seconds. */
  description_time: number | null;
  creator: string | null;
  creator_name: string | null;
  creator_phone: string | null;
  /** Unix seconds. */
  creation_time: number | null;
  is_locked: boolean;
  /** Disappearing-message timer in seconds; null or 0 means off. */
  ephemeral_secs: number | null;
  parent_subject: string | null;
  metadata_fetched_at: number | null;
  /** Owner first, then admins, then members, each by name. */
  participants: GroupParticipant[];
  connected: boolean;
  send_block_reason: ChatSendBlockReason | null;
  /** A fetch failed but cached metadata is shown. */
  fetch_error: string | null;
  /** This number is an admin (or the owner) of the group. Absent from older daemons. */
  is_admin?: boolean;
}

/** A one-to-one chat of a linked number, known from its stored messages. */
export interface PersonalChat {
  kind: 'personal';
  account_id: string;
  /** `…@s.whatsapp.net`, or `…@lid` while the phone number is unresolved. */
  jid: string;
  /** `+628…` when known. */
  phone_number: string | null;
  /** Contact name, else the history-sync chat name, else the push name. */
  name: string | null;
  avatar_url: string | null;
  /** Unix ms of the newest stored message. */
  last_message_at: number | null;
  message_count: number;
  updated_at: number;
  /** Incoming stored messages newer than `read_upto_ms`. Absent from older daemons. */
  unread_count?: number;
  /** Marked unread here or on the phone. */
  marked_unread?: boolean;
  /** The read point: incoming messages after it are unread. */
  read_upto_ms?: number | null;
}

export interface PersonalChatDetail extends PersonalChat {
  /** Contact groups the person belongs to. */
  contact_groups: GroupTag[];
  connected: boolean;
  send_block_reason: 'offline' | null;
}

export type Chat = GroupChat | PersonalChat;
export type ChatDetail = GroupChatDetail | PersonalChatDetail;

export interface ChatMessage {
  id: number;
  message_id: string;
  sender_jid: string | null;
  sender_phone: string | null;
  sender_name: string | null;
  push_name: string | null;
  from_me: boolean;
  timestamp_ms: number;
  kind:
    | 'text'
    | 'image'
    | 'video'
    | 'audio'
    | 'document'
    | 'sticker'
    | 'reaction'
    | 'system'
    | 'other';
  /** Text, or the caption of a media message. */
  body: string | null;
  file_name: string | null;
  mime_type: string | null;
  /** `data:image/jpeg;base64,…` preview. */
  thumbnail: string | null;
  quoted_id: string | null;
  quoted_sender: string | null;
  quoted_sender_name: string | null;
  quoted_body: string | null;
  origin: 'live' | 'history' | 'sent';
  link: LinkPreview | null;
  /** Own messages only; null (or absent from older daemons) when unknown. */
  status?: MessageStatus | null;
  /** Own messages in groups only: how many members got, read and played it. */
  receipts?: MessageReceipts | null;
  /** A photo or video sent in HD: its media is the HD file. Absent from older daemons. */
  hd?: boolean;
  /**
   * Deleted for everyone, by its sender or by a group admin: its content fields are empty and
   * `kind` is what it was. Absent from older daemons.
   */
  deleted?: 'sender' | 'admin' | null;
  /** Unix ms of the latest edit applied. Absent from older daemons. */
  edited_ms?: number | null;
}

export type MessageStatus = 'pending' | 'sent' | 'delivered' | 'read' | 'played' | 'error';

/** Cumulative counts: `delivered` includes members who read, `read` those who played. */
export interface MessageReceipts {
  delivered: number;
  read: number;
  played: number;
  /** Group members other than you, when known. */
  total: number | null;
}

/** One member's receipts for an own message. */
export interface ReceiptMember {
  jid: string;
  phone: string | null;
  name: string | null;
  delivered_ms: number | null;
  read_ms: number | null;
  played_ms: number | null;
}

export interface MessageReceiptInfo {
  message_id: string;
  total: number | null;
  members: ReceiptMember[];
}

/** The preview card WhatsApp attached to a text message's link. */
export interface LinkPreview {
  url: string;
  title: string | null;
  description: string | null;
  /** `data:image/jpeg;base64,…` when embedded. */
  thumbnail: string | null;
  /** The preview image is on WhatsApp's CDN: load it from the message's preview URL. */
  remote_thumbnail: boolean;
}

/** The last on-demand history request of a chat and the phone's answer to it. */
export interface ChatHistorySync {
  requested_at_ms: number;
  /** Null while the phone has not answered. */
  answered_at_ms: number | null;
  /** New messages the answer stored. */
  received: number;
  /** What the phone says is left; `no_access`: older messages stay on the phone. */
  status: 'more_available' | 'complete' | 'no_access' | null;
}

export interface ChatMessagePage {
  /** Newest first. */
  messages: ChatMessage[];
  /** Same as `has_more_before`; kept for the MCP tool. */
  has_more: boolean;
  /** Stored rows older than the oldest returned one exist. */
  has_more_before: boolean;
  /** Stored rows newer than the newest returned one exist. */
  has_more_after: boolean;
  /** With `around` / `around_ms`: the row id of the message the page is centred on. */
  anchor_id?: number;
  history_sync: ChatHistorySync | null;
  /** Server clock at the answer; the next `changed_since` poll starts there. */
  now_ms?: number;
}

/**
 * One stored message matching a search. `snippet` is plain text with each matched term between
 * U+0002 and U+0003, and `…` where the text was cut.
 */
export interface ChatSearchHit {
  account_id: string;
  chat_jid: string;
  chat_kind: 'group' | 'personal';
  chat_title: string | null;
  message_id: string;
  row_id: number;
  timestamp_ms: number;
  from_me: boolean;
  sender_name: string | null;
  snippet: string;
}

/** Search hit order: best match first, or newest message first. */
export type ChatSearchSort = 'relevance' | 'recent';

export interface ToastItem {
  id: string;
  message: string;
  type: 'success' | 'error' | 'info';
}

export type ActiveModal =
  | { type: 'add_account'; accountId?: string }
  | { type: 'qr'; accountId: string }
  | { type: 'pair_phone'; accountId: string }
  | {
      type: 'direct_message';
      jid?: string;
      name?: string;
      accountId?: string;
      preserveState?: boolean;
    }
  | { type: 'add_contacts'; campaignId: number }
  | { type: 'import_recipients'; campaignId: number }
  | { type: 'import_contacts' }
  | { type: 'create_campaign'; preserveState?: boolean }
  | { type: 'rename_campaign'; campaignId: number; currentName: string }
  | { type: 'duplicate_campaign'; campaignId: number; currentName: string; targetCount: number }
  | { type: 'rename_account'; accountId: string; currentName: string }
  | { type: 'edit_contact'; jid: string; currentName: string }
  | {
      type: 'confirm';
      title: string;
      message: string;
      /** What the button says instead of "Delete". */
      confirmLabel?: string;
      onConfirm: () => void | Promise<void>;
    }
  | {
      type: 'cut_video';
      campaignId?: number;
      fileName: string;
      videoUrl: string;
      fileSize: number;
      returnToDirectMessage?: boolean;
      returnToCreateCampaign?: boolean;
      onTrim?: (params: {
        startTime: number;
        endTime: number;
        mute: boolean;
        preserveHd: boolean;
      }) => void | Promise<void>;
    }
  | {
      type: 'edit_photo';
      campaignId?: number;
      fileName: string;
      imageUrl: string;
      returnToDirectMessage?: boolean;
      returnToCreateCampaign?: boolean;
      onSave?: (editedDataUrl: string, thumbnailB64?: string) => void | Promise<void>;
    }
  | null;
