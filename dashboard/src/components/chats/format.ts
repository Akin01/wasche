import type {
  ChatMessage,
  ChatSendBlockReason,
  GroupChat,
  GroupChatRole,
  PersonalChat
} from '../types';
import { phoneText } from '../MaskedPhone';

export const groupTitle = (g: Pick<GroupChat, 'subject'>) => g.subject?.trim() || 'Unnamed group';

/**
 * A person's name, else their number as plain text (masked unless revealed), else a placeholder
 * while WhatsApp has not resolved the chat to a number.
 */
export const personalTitle = (p: Pick<PersonalChat, 'name' | 'phone_number'>) =>
  p.name?.trim() || (p.phone_number ? phoneText(phoneLabel(p.phone_number)) : 'Unknown number');

/** Up to two letters for an avatar: the first letters of the first two words. */
export function initials(name: string): string {
  const words = name
    .replace(/[^\p{L}\p{N}\s]/gu, ' ')
    .trim()
    .split(/\s+/)
    .filter(Boolean);
  if (words.length === 0) return '#';
  if (words.length === 1) return Array.from(words[0]).slice(0, 2).join('').toUpperCase();
  return (Array.from(words[0])[0] + Array.from(words[1])[0]).toUpperCase();
}

/** A phone number or JID user part with a leading "+" when it is a bare number. */
export function phoneLabel(phoneOrJid: string): string {
  const user = phoneOrJid.endsWith('@s.whatsapp.net') ? phoneOrJid.split('@')[0] : phoneOrJid;
  return /^\d+$/.test(user) ? `+${user}` : user;
}

/** Sender name colors, readable on the card background. */
const SENDER_COLORS = [
  'text-info',
  'text-warning',
  'text-accent-hover',
  'text-sender-rose',
  'text-sender-violet',
  'text-sender-orange'
];

/** Same sender, same color, in every group and session. */
export function senderColor(key: string): string {
  let h = 0x811c9dc5;
  for (let i = 0; i < key.length; i++) h = Math.imul(h ^ key.charCodeAt(i), 0x01000193);
  return SENDER_COLORS[(h >>> 0) % SENDER_COLORS.length];
}

export const ROLE_LABEL: Record<GroupChatRole, string> = {
  superadmin: 'Owner',
  admin: 'Admin',
  member: 'Member'
};

const BADGE = 'inline-flex items-center px-2 py-0.5 rounded text-[11px] font-bold leading-[14px]';
export const ROLE_BADGE: Record<GroupChatRole | 'you' | 'offline' | 'left', string> = {
  superadmin: `${BADGE} bg-warning-dim text-warning`,
  admin: `${BADGE} bg-accent-dim text-accent-hover`,
  member: `${BADGE} bg-surface text-text-secondary`,
  you: `${BADGE} bg-info-dim text-info`,
  // Lighter than --color-danger, which is 4.14:1 on its own dim background; this is 5.35:1.
  offline: `${BADGE} bg-danger-dim text-danger-light`,
  left: `${BADGE} bg-surface text-text-muted`
};

export const KIND_LABEL: Partial<Record<ChatMessage['kind'], string>> = {
  image: 'Photo',
  video: 'Video',
  audio: 'Audio',
  document: 'Document',
  sticker: 'Sticker'
};

const pad = (n: number) => String(n).padStart(2, '0');

export const formatTime = (ms: number) =>
  new Date(ms).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });

/** "Today", "Yesterday", else the date (with the year when it is not this year). */
export function dayLabel(ms: number): string {
  const date = new Date(ms);
  const today = new Date();
  const yesterday = new Date(today.getFullYear(), today.getMonth(), today.getDate() - 1);
  if (date.toDateString() === today.toDateString()) return 'Today';
  if (date.toDateString() === yesterday.toDateString()) return 'Yesterday';
  return date.toLocaleDateString([], {
    day: 'numeric',
    month: 'short',
    year: date.getFullYear() === today.getFullYear() ? undefined : 'numeric'
  });
}

/** Unix seconds as local `YYYY-MM-DD HH:MM`. */
export function formatDateTime(secs: number): string {
  const d = new Date(secs * 1000);
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

/** Unix seconds as "today at 20:34", "yesterday at 09:12" or "28 Nov at 14:05". */
export function whenLabel(secs: number): string {
  const day = dayLabel(secs * 1000);
  const lead = day === 'Today' || day === 'Yesterday' ? day.toLowerCase() : day;
  return `${lead} at ${formatTime(secs * 1000)}`;
}

/** WhatsApp's disappearing-message timers by name, any other length in days or hours. */
export function formatDisappearing(secs: number | null): string {
  if (!secs) return 'Off';
  const days = secs / 86_400;
  if (days >= 1 && Number.isInteger(days)) return days === 1 ? '24 hours' : `${days} days`;
  const hours = Math.round(secs / 3600);
  return `${hours} hour${hours === 1 ? '' : 's'}`;
}

/** A chat list's last-message time: the time today, else "Yesterday" or the date. */
export function listTime(ms: number): string {
  return new Date(ms).toDateString() === new Date().toDateString() ? formatTime(ms) : dayLabel(ms);
}

/** Why the composer is locked, worded for the operator. */
export function sendBlockMessage(reason: ChatSendBlockReason, accountId: string): string {
  switch (reason) {
    case 'announcement_only':
      return 'Only admins can send messages to this announcement-only group.';
    case 'offline':
      return `${accountId} is offline. Reconnect it on the Devices page to send messages.`;
    case 'left':
      return `${accountId} left this group, so it can't send messages here.`;
    case 'not_participant':
      return `${accountId} isn't a participant of this group, so it can't send messages here.`;
  }
}

/** A chat counts as unread with unread messages or when marked unread. */
export const isUnread = (c: Pick<GroupChat, 'unread_count' | 'marked_unread'>) =>
  (c.unread_count ?? 0) > 0 || !!c.marked_unread;

/** A count on a badge: at most "99+". */
export const badgeCount = (n: number) => (n > 99 ? '99+' : String(n));

/** Spoken form of a chat's unread state, for its accessible name; empty when read. */
export function unreadLabel(c: Pick<GroupChat, 'unread_count' | 'marked_unread'>): string {
  const n = c.unread_count ?? 0;
  if (n > 0) return `${n} unread message${n === 1 ? '' : 's'}`;
  return c.marked_unread ? 'marked unread' : '';
}
