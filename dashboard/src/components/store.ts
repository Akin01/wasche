import { createSignal, type Accessor } from 'solid-js';
import { phoneText } from './MaskedPhone';
import { sendBlockMessage } from './chats/format';
import type {
  Account,
  FullHistorySync,
  HistorySyncRun,
  Campaign,
  CampaignDetails,
  Chat,
  ChatDetail,
  ChatHistorySync,
  ChatKind,
  ChatMessage,
  ChatMessagePage,
  ChatSearchHit,
  ChatSearchSort,
  ChatSendBlockReason,
  Contact,
  ContactGroup,
  GroupChat,
  PersonalChat,
  MessageReceiptInfo,
  MessageReceipts,
  MessageStatus,
  ImportInvalidRow,
  ToastItem,
  ActiveModal,
  AttachmentInfo
} from './types';
import { getAccountStatusState } from './types';

export type View = 'campaigns' | 'campaign-detail' | 'devices' | 'contacts' | 'chats';

const getInitialView = (): View => {
  if (typeof window === 'undefined') return 'campaigns';
  const path = window.location.pathname;
  if (path.startsWith('/devices')) return 'devices';
  if (path.startsWith('/contacts')) return 'contacts';
  if (path.startsWith('/chats')) return 'chats';
  const urlId = new URLSearchParams(window.location.search).get('id');
  if (urlId) return 'campaign-detail';
  return 'campaigns';
};
const getInitialCampId = (): number | null => {
  if (typeof window === 'undefined') return null;
  const urlId = new URLSearchParams(window.location.search).get('id');
  return urlId ? parseInt(urlId) : null;
};
export const [view, setView] = createSignal<View>(getInitialView());
export const [selectedCampaignId, setSelectedCampaignId] = createSignal<number | null>(
  getInitialCampId()
);
export const [detailTab, setDetailTab] = createSignal<'contacts' | 'template' | 'runs'>('contacts');

// Domain Data Signals with localStorage SWR cache
const getInitialAccounts = (): Account[] => {
  if (typeof window !== 'undefined') {
    try {
      const cached = localStorage.getItem('wasche_cached_accounts');
      if (cached) {
        const parsed = JSON.parse(cached);
        if (Array.isArray(parsed) && parsed.length > 0) return parsed;
      }
    } catch {}
  }
  return [];
};
export const [accounts, setAccounts] = createSignal<Account[]>(getInitialAccounts());
/** Account ids of a campaign's sender pool: its `account_id` lists them, or is `all`. */
export const campaignSenderIds = (accountId: string): string[] =>
  accountId.trim().toLowerCase() === 'all'
    ? accounts().map((a) => a.account_id)
    : accountId
        .split(',')
        .map((s) => s.trim())
        .filter(Boolean);
/** WhatsApp profile name `{sender_name}` renders to for this account; '' when it has none. */
export const senderProfileName = (accountId: string): string =>
  accounts()
    .find((a) => a.account_id === accountId)
    ?.push_name?.trim() ?? '';
export const [campaigns, setCampaigns] = createSignal<Campaign[]>([]);
/** False until the first campaigns request settles, so views can tell "loading" from "none". */
export const [campaignsLoaded, setCampaignsLoaded] = createSignal(false);
export const [contacts, setContacts] = createSignal<Contact[]>([]);
export const [contactsTotal, setContactsTotal] = createSignal(0);
export const [contactsLoading, setContactsLoading] = createSignal(false);
export const [contactsHasMore, setContactsHasMore] = createSignal(true);
export const [selectedAccountForContacts, setSelectedAccountForContacts] =
  createSignal<string>('all');
export const [contactsSearchQuery, setContactsSearchQuery] = createSignal<string>('');
export const [contactGroups, setContactGroups] = createSignal<ContactGroup[]>([]);
/** Unfiltered size of the contacts archive (sidebar badge and the group tree root). */
export const [contactsArchiveTotal, setContactsArchiveTotal] = createSignal(0);
/** Contacts linked to each account id (the device tree). */
export const [accountContactCounts, setAccountContactCounts] = createSignal<Record<string, number>>(
  {}
);
export const [selectedGroupForContacts, setSelectedGroupForContacts] = createSignal<number | null>(
  null
);

export const [selectedRunId, setSelectedRunId] = createSignal<number | null>(null);
export const [selectedCampaignDetails, setSelectedCampaignDetails] =
  createSignal<CampaignDetails | null>(null);
export const [campaignAttachment, setCampaignAttachment] = createSignal<AttachmentInfo | null>(
  null
);
export const [campaignAttachments, setCampaignAttachments] = createSignal<AttachmentInfo[]>([]);
// UI Controls & Layout
export const [sidebarCollapsed, setSidebarCollapsed] = createSignal<boolean>(
  typeof window !== 'undefined' ? localStorage.getItem('wasche_sidebar_collapsed') === '1' : false
);
export const [mobileSidebarOpen, setMobileSidebarOpen] = createSignal<boolean>(false);
export const [toasts, setToasts] = createSignal<ToastItem[]>([]);
export const [activeModal, setActiveModal] = createSignal<ActiveModal>(null);

if (typeof window !== 'undefined') {
  (window as any).__store = {
    selectedCampaignDetails,
    setSelectedCampaignDetails,
    view,
    setView,
    selectedCampaignId,
    setSelectedCampaignId,
    fetchCampaignDetails,
    activeModal,
    setActiveModal
  };
}
const plural = (n: number, word: string) => `${n} ${word}${n === 1 ? '' : 's'}`;

const ACTION_TOAST: Record<string, string> = {
  pause: 'Campaign paused',
  resume: 'Campaign resumed',
  abort: 'Campaign aborted',
  rerun: 'Campaign restarted',
  retry_failed: 'Retrying failed recipients',
  delete: 'Campaign deleted',
  resend_aborted: 'Resending aborted recipients',
  send_new: 'Sending to new recipients'
};

// Toast Notification
export function showToast(message: string, type: 'success' | 'error' | 'info' = 'success') {
  const id = Math.random().toString(36).slice(2, 9);
  setToasts((prev) => [...prev, { id, message, type }]);
  setTimeout(() => {
    setToasts((prev) => prev.filter((t) => t.id !== id));
  }, 3500);
}

// Navigation Helper
export function switchView(newView: View, campaignId: number | null = null, pushHistory = true) {
  setView(newView);
  if (campaignId !== null) {
    setSelectedCampaignId(campaignId);
    fetchCampaignDetails(campaignId);
    fetchCampaignAttachments(campaignId);
  } else if (newView === 'campaigns') {
    setSelectedCampaignId(null);
    setSelectedCampaignDetails(null);
  }
  setMobileSidebarOpen(false);

  if (pushHistory && typeof window !== 'undefined') {
    if (newView === 'devices') {
      if (window.location.pathname !== '/devices') {
        window.history.pushState({ view: newView }, '', '/devices');
      }
    } else if (newView === 'contacts') {
      if (window.location.pathname !== '/contacts') {
        window.history.pushState({ view: newView }, '', '/contacts');
      }
    } else if (newView === 'chats') {
      const path = currentChatsPath();
      if (window.location.pathname + window.location.search !== path) {
        window.history.pushState({ view: newView }, '', path);
      }
    } else if (newView === 'campaign-detail' && campaignId !== null) {
      window.history.pushState({ view: newView, campaignId }, '', `/campaign?id=${campaignId}`);
    } else {
      if (window.location.pathname !== '/campaign' || window.location.search) {
        window.history.pushState({ view: newView }, '', '/campaign');
      }
    }
  }
}

// API Functions
let lastAutoOpenedRunningRunId: number | null = null;
let accountsReqCounter = 0;
let latestAppliedAccountsReq = 0;
export async function fetchAccounts() {
  const reqId = ++accountsReqCounter;
  try {
    const res = await fetch('/api/accounts');
    if (res.ok && reqId >= latestAppliedAccountsReq) {
      latestAppliedAccountsReq = reqId;
      const data: Account[] = await res.json();
      if (JSON.stringify(data) !== JSON.stringify(accounts())) {
        setAccounts(data);
        if (typeof window !== 'undefined') {
          try {
            if (data.length > 0) {
              localStorage.setItem('wasche_cached_accounts', JSON.stringify(data));
            } else {
              localStorage.removeItem('wasche_cached_accounts');
            }
          } catch {}
        }
      }
    }
  } catch (e: unknown) {
    console.error('Error fetching accounts', e);
  }
}

export async function fetchCampaigns() {
  try {
    const res = await fetch('/api/campaigns');
    if (res.ok) {
      const data: Campaign[] = await res.json();
      if (JSON.stringify(data) !== JSON.stringify(campaigns())) {
        setCampaigns(data);
      }
    }
  } catch (e: unknown) {
    console.error('Error fetching campaigns', e);
  } finally {
    setCampaignsLoaded(true);
  }
}

export async function fetchCampaignDetails(campaignId: number) {
  try {
    const res = await fetch(`/api/campaigns/${campaignId}`);
    if (res.ok) {
      const data: CampaignDetails = await res.json();
      if (JSON.stringify(data) !== JSON.stringify(selectedCampaignDetails())) {
        setSelectedCampaignDetails(data);
        const runs = data.runs || [];
        const currentSelected = selectedRunId();
        const runningRun = runs.find((r) => r.status === 'running');

        if (runningRun) {
          if (
            runningRun.id !== lastAutoOpenedRunningRunId ||
            !currentSelected ||
            !runs.some((r) => r.id === currentSelected)
          ) {
            lastAutoOpenedRunningRunId = runningRun.id;
            setSelectedRunId(runningRun.id);
            setDetailTab('runs');
          }
        } else {
          lastAutoOpenedRunningRunId = null;
          if (!currentSelected || !runs.some((r) => r.id === currentSelected)) {
            setSelectedRunId(runs[0]?.id || null);
          }
        }
        await fetchCampaignAttachments(campaignId);
      }
    }
  } catch (e: unknown) {
    console.error(`Error fetching campaign ${campaignId} details`, e);
  }
}

const contactsUrl = (
  limit: number,
  offset: number,
  query: string,
  account: string,
  groupId: number | null
) =>
  `/api/contacts?limit=${limit}&offset=${offset}&q=${encodeURIComponent(query)}&account_id=${encodeURIComponent(account)}&account=${encodeURIComponent(account)}${groupId !== null ? `&group_id=${groupId}` : ''}`;

/** Older rows may only carry `id`; the dashboard keys contacts by `jid`. */
const toContact = (c: Contact): Contact => ({ ...c, jid: c.jid || c.id || '' });

export async function fetchContacts(
  query = '',
  account = 'all',
  append = false,
  groupId: number | null = null
) {
  setContactsLoading(true);
  try {
    const offset = append ? contacts().length : 0;
    const res = await fetch(contactsUrl(50, offset, query, account, groupId));
    if (res.ok) {
      const data = await res.json();
      const list: Contact[] = (data.contacts || []).map(toContact);
      setContacts((prev) => (append ? [...prev, ...list] : list));
      setContactsTotal(data.total || 0);
      setContactsHasMore(list.length >= 50);
    }
  } catch (e: unknown) {
    console.error('Error fetching contacts', e);
  } finally {
    setContactsLoading(false);
  }
}

/**
 * Every contact matching the filters, in pages of 1000, without touching the shared list
 * (for "Select all" in pickers).
 */
export async function fetchAllContacts(
  query: string,
  account: string,
  groupId: number | null
): Promise<Contact[]> {
  const PAGE = 1000;
  const all: Contact[] = [];
  for (;;) {
    const res = await fetch(contactsUrl(PAGE, all.length, query, account, groupId));
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    const data = await res.json();
    const list: Contact[] = (data.contacts || []).map(toContact);
    all.push(...list);
    if (list.length < PAGE) return all;
  }
}

/** Reloads the Contacts page list with its current search, account and group filters. */
export function refreshContactsView(groupId: number | null = selectedGroupForContacts()) {
  return fetchContacts(contactsSearchQuery(), selectedAccountForContacts(), false, groupId);
}

/** Reloads the group list, the unfiltered archive size and the per-account contact counts. */
export async function fetchContactGroups() {
  try {
    const [groupsRes, totalRes, accountsRes] = await Promise.all([
      fetch('/api/contact-groups'),
      fetch('/api/contacts?limit=1'),
      fetch('/api/contacts/accounts')
    ]);
    if (groupsRes.ok) {
      const data = await groupsRes.json();
      setContactGroups(data.groups || []);
    }
    if (totalRes.ok) {
      const data = await totalRes.json();
      setContactsArchiveTotal(data.total || 0);
    }
    if (accountsRes.ok) {
      const data: { accounts?: { account_id: string; contact_count: number }[] } =
        await accountsRes.json();
      setAccountContactCounts(
        Object.fromEntries((data.accounts || []).map((a) => [a.account_id, a.contact_count]))
      );
    }
  } catch (e: unknown) {
    console.error('Error fetching contact groups', e);
  }
}

export async function createContactGroup(
  name: string,
  description?: string
): Promise<ContactGroup | null> {
  try {
    const res = await fetch('/api/contact-groups', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ name, description: description || undefined })
    });
    const data = await res.json();
    if (res.ok && data.success) {
      showToast(`Group "${data.group?.name ?? name}" created`, 'success');
      await fetchContactGroups();
      return data.group ?? null;
    }
    showToast(data.error || 'Could not create group', 'error');
  } catch (e: unknown) {
    const msg = e instanceof Error ? e.message : String(e);
    showToast(`Could not create the group: ${msg}`, 'error');
  }
  return null;
}

export async function renameContactGroup(id: number, name: string): Promise<boolean> {
  try {
    const res = await fetch(`/api/contact-groups/${id}`, {
      method: 'PUT',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ name })
    });
    const data = await res.json();
    if (res.ok && data.success) {
      showToast('Group renamed', 'success');
      await Promise.all([fetchContactGroups(), refreshContactsView()]);
      return true;
    }
    showToast(data.error || 'Could not rename group', 'error');
  } catch (e: unknown) {
    const msg = e instanceof Error ? e.message : String(e);
    showToast(`Could not rename the group: ${msg}`, 'error');
  }
  return false;
}

/** Sets a group's color (`#rrggbb`), or `null` to go back to the automatic one. */
export async function setContactGroupColor(id: number, color: string | null): Promise<boolean> {
  try {
    const res = await fetch(`/api/contact-groups/${id}`, {
      method: 'PUT',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ color })
    });
    const data = await res.json();
    if (res.ok && data.success) {
      // Contacts carry their groups' colors in their badges, so the list reloads too.
      await Promise.all([fetchContactGroups(), refreshContactsView()]);
      return true;
    }
    showToast(data.error || 'Could not change group color', 'error');
  } catch (e: unknown) {
    const msg = e instanceof Error ? e.message : String(e);
    showToast(`Could not change the group color: ${msg}`, 'error');
  }
  return false;
}

export async function deleteContactGroup(id: number): Promise<boolean> {
  try {
    const res = await fetch(`/api/contact-groups/${id}`, { method: 'DELETE' });
    const data = await res.json();
    if (res.ok && data.success) {
      showToast('Group deleted (contacts kept)', 'success');
      const wasSelected = selectedGroupForContacts() === id;
      if (wasSelected) setSelectedGroupForContacts(null);
      await Promise.all([
        fetchContactGroups(),
        refreshContactsView(wasSelected ? null : selectedGroupForContacts())
      ]);
      return true;
    }
    showToast(data.error || 'Could not delete group', 'error');
  } catch (e: unknown) {
    const msg = e instanceof Error ? e.message : String(e);
    showToast(`Could not delete the group: ${msg}`, 'error');
  }
  return false;
}

export async function addContactsToGroup(groupId: number, contactIds: string[]): Promise<boolean> {
  if (contactIds.length === 0) return false;
  try {
    const res = await fetch(`/api/contact-groups/${groupId}/members`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ contact_ids: contactIds })
    });
    const data = await res.json();
    if (res.ok && data.success) {
      showToast(`Added ${plural(data.added ?? contactIds.length, 'contact')} to group`, 'success');
      await Promise.all([fetchContactGroups(), refreshContactsView()]);
      return true;
    }
    showToast(data.error || 'Could not assign contacts to group', 'error');
  } catch (e: unknown) {
    const msg = e instanceof Error ? e.message : String(e);
    showToast(`Could not assign contacts: ${msg}`, 'error');
  }
  return false;
}

export async function removeContactsFromGroup(
  groupId: number,
  contactIds: string[]
): Promise<boolean> {
  if (contactIds.length === 0) return false;
  try {
    const res = await fetch(`/api/contact-groups/${groupId}/members/delete`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ contact_ids: contactIds })
    });
    const data = await res.json();
    if (res.ok && data.success) {
      showToast(
        `Removed ${plural(data.removed ?? contactIds.length, 'contact')} from group`,
        'success'
      );
      await Promise.all([fetchContactGroups(), refreshContactsView()]);
      return true;
    }
    showToast(data.error || 'Could not remove contacts from group', 'error');
  } catch (e: unknown) {
    const msg = e instanceof Error ? e.message : String(e);
    showToast(`Could not remove contacts from the group: ${msg}`, 'error');
  }
  return false;
}

/** Deletes contacts from the archive (group memberships and account links go with them). */
export async function deleteContacts(contactIds: string[]): Promise<boolean> {
  if (contactIds.length === 0) return false;
  try {
    const res = await fetch('/api/contacts/delete', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ contact_ids: contactIds })
    });
    const data = await res.json();
    if (res.ok && data.success) {
      const deleted: number = data.deleted ?? 0;
      showToast(`Deleted ${deleted} contact${deleted === 1 ? '' : 's'}`, 'success');
      await Promise.all([fetchContactGroups(), refreshContactsView()]);
      return true;
    }
    showToast(data.error || 'Could not delete contacts', 'error');
  } catch (e: unknown) {
    const msg = e instanceof Error ? e.message : String(e);
    showToast(`Could not delete contacts: ${msg}`, 'error');
  }
  return false;
}

export interface ContactImportResult {
  imported: number;
  invalid: ImportInvalidRow[];
  group: ContactGroup | null;
}

export async function importContacts(payload: {
  contacts: Array<{ phone_number: string; name?: string }>;
  default_country_code?: string;
  account_id?: string;
  group_id?: number;
  new_group_name?: string;
}): Promise<ContactImportResult | null> {
  try {
    const res = await fetch('/api/contacts/import', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(payload)
    });
    const data = await res.json();
    if (res.ok && data.success) {
      showToast(`Imported ${plural(data.imported ?? 0, 'contact')}`, 'success');
      await Promise.all([fetchContactGroups(), refreshContactsView()]);
      return {
        imported: data.imported ?? 0,
        invalid: data.invalid || [],
        group: data.group ?? null
      };
    }
    showToast(data.error || 'Could not import contacts', 'error');
  } catch (e: unknown) {
    const msg = e instanceof Error ? e.message : String(e);
    showToast(`Could not import contacts: ${msg}`, 'error');
  }
  return null;
}

export async function pollData() {
  // Pause background polling while a form modal is open so dropdowns and inputs are never reset
  const m = activeModal();
  if (m !== null && m.type !== 'qr') {
    return;
  }
  await Promise.all([fetchAccounts(), fetchCampaigns()]);
  const campId = selectedCampaignId();
  if (view() === 'campaign-detail' && campId !== null) {
    await fetchCampaignDetails(campId);
  } else if (view() === 'chats') {
    await pollChats();
  }
}

export async function controlCampaign(
  id: number,
  action:
    | 'pause'
    | 'resume'
    | 'abort'
    | 'rerun'
    | 'retry_failed'
    | 'delete'
    | 'resend_aborted'
    | 'send_new'
) {
  try {
    const starting =
      action === 'rerun' ||
      action === 'retry_failed' ||
      action === 'resume' ||
      action === 'resend_aborted' ||
      action === 'send_new';
    if (starting) {
      lastAutoOpenedRunningRunId = null;
      setSelectedRunId(null);
      setDetailTab('runs');
    }
    if (starting) {
      const targetCamp = campaigns().find((c) => c.id === id);
      if (targetCamp) {
        const isAll = targetCamp.account_id.trim().toLowerCase() === 'all';
        const targetAccounts = isAll
          ? accounts().map((a) => a.account_id.toLowerCase())
          : targetCamp.account_id
              .split(',')
              .map((s) => s.trim().toLowerCase())
              .filter(Boolean);

        for (const other of campaigns()) {
          if (other.status === 'running' && other.id !== id) {
            const otherIsAll = other.account_id.trim().toLowerCase() === 'all';
            const otherAccounts = otherIsAll
              ? accounts().map((a) => a.account_id.toLowerCase())
              : other.account_id
                  .split(',')
                  .map((s) => s.trim().toLowerCase())
                  .filter(Boolean);

            let conflictAccount: string | null = null;
            if (isAll || otherIsAll) {
              conflictAccount = isAll ? targetAccounts[0] || 'all' : otherAccounts[0] || 'all';
            } else {
              conflictAccount = targetAccounts.find((t) => otherAccounts.includes(t)) || null;
            }

            if (conflictAccount) {
              showToast(
                `Could not start campaign #${id}: sender account '${conflictAccount}' is currently active in campaign #${other.id} ('${other.name}'). Pause or complete the existing campaign first.`,
                'error'
              );
              return;
            }
          }
        }
      }
    }
    const res = await fetch(`/api/control/${id}/${action}`, { method: 'POST' });
    const data = await res.json();
    if (data.success) {
      showToast(ACTION_TOAST[action], 'success');
      await Promise.all([fetchCampaigns(), fetchCampaignDetails(id)]);
    } else {
      showToast(data.error || 'Could not update the campaign', 'error');
    }
  } catch (e: unknown) {
    const msg = e instanceof Error ? e.message : String(e);
    showToast(`Could not reach Wasche: ${msg}`, 'error');
  }
}

export async function deleteCampaign(id: number) {
  try {
    const res = await fetch(`/api/control/${id}/delete`, { method: 'POST' });
    const data = await res.json();
    if (data.success) {
      showToast('Campaign deleted', 'success');
      switchView('campaigns');
      await fetchCampaigns();
    } else {
      showToast(data.error || 'Could not delete campaign', 'error');
    }
  } catch (e: unknown) {
    const msg = e instanceof Error ? e.message : String(e);
    showToast(`Could not reach Wasche: ${msg}`, 'error');
  }
}

export async function renameCampaign(id: number, newName: string) {
  try {
    const res = await fetch(`/api/campaigns/${id}/rename`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ name: newName })
    });
    const data = await res.json();
    if (data.success) {
      showToast('Campaign renamed', 'success');
      await Promise.all([fetchCampaigns(), fetchCampaignDetails(id)]);
      setActiveModal(null);
    } else {
      showToast(data.error || 'Could not rename campaign', 'error');
    }
  } catch (e: unknown) {
    const msg = e instanceof Error ? e.message : String(e);
    showToast(`Could not rename the campaign: ${msg}`, 'error');
  }
}

/** Copies a campaign into a new draft, then opens the copy. */
export async function duplicateCampaign(
  id: number,
  includeRecipients: boolean,
  name: string
): Promise<boolean> {
  try {
    const res = await fetch(`/api/campaigns/${id}/duplicate`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ include_recipients: includeRecipients, name })
    });
    const data = await res.json();
    if (res.ok && data.success) {
      const copy: Campaign = data.campaign;
      showToast(
        includeRecipients
          ? `Duplicated with ${plural(copy.total_count, 'target contact')}`
          : 'Duplicated without target contacts',
        'success'
      );
      setActiveModal(null);
      await fetchCampaigns();
      switchView('campaign-detail', copy.id);
      return true;
    }
    showToast(data.error || 'Could not duplicate the campaign', 'error');
  } catch (e: unknown) {
    const msg = e instanceof Error ? e.message : String(e);
    showToast(`Could not duplicate the campaign: ${msg}`, 'error');
  }
  return false;
}

export async function updateCampaignTemplate(id: number, template: string) {
  try {
    const res = await fetch(`/api/campaigns/${id}/template`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ template, template_body: template })
    });
    const data = await res.json();
    if (data.success) {
      showToast('Template body saved', 'success');
      await fetchCampaignDetails(id);
    } else {
      showToast(data.error || 'Could not update template', 'error');
    }
  } catch (e: unknown) {
    const msg = e instanceof Error ? e.message : String(e);
    showToast(`Could not update the template: ${msg}`, 'error');
  }
}

export async function addCampaignSender(campaignId: number, accountId: string) {
  try {
    const targetCamp = campaigns().find((c) => c.id === campaignId);
    if (targetCamp && targetCamp.status === 'running') {
      const cleanAcc = accountId.trim().toLowerCase();
      const isAll = cleanAcc === 'all';
      for (const other of campaigns()) {
        if (other.status === 'running' && other.id !== campaignId) {
          const otherIsAll = other.account_id.trim().toLowerCase() === 'all';
          const otherAccounts = otherIsAll
            ? accounts().map((a) => a.account_id.toLowerCase())
            : other.account_id
                .split(',')
                .map((s) => s.trim().toLowerCase())
                .filter(Boolean);

          if (isAll || otherIsAll || otherAccounts.includes(cleanAcc)) {
            showToast(
              `Could not add sender '${accountId}' to running campaign #${campaignId}: account is currently active in campaign #${other.id} ('${other.name}').`,
              'error'
            );
            return;
          }
        }
      }
    }
    const res = await fetch(`/api/campaigns/${campaignId}/senders/add`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ account_id: accountId })
    });
    const data = await res.json();
    if (data.success) {
      showToast(`Added sender '${accountId}'`, 'success');
      await fetchCampaignDetails(campaignId);
    } else {
      showToast(data.error || 'Could not add sender', 'error');
    }
  } catch (e: unknown) {
    const msg = e instanceof Error ? e.message : String(e);
    showToast(`Could not add the sender: ${msg}`, 'error');
  }
}

export async function removeCampaignSender(campaignId: number, accountId: string) {
  try {
    const res = await fetch(`/api/campaigns/${campaignId}/senders/remove`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ account_id: accountId })
    });
    const data = await res.json();
    if (data.success) {
      showToast(`Removed sender '${accountId}'`, 'success');
      await fetchCampaignDetails(campaignId);
    } else {
      showToast(data.error || 'Could not remove sender', 'error');
    }
  } catch (e: unknown) {
    const msg = e instanceof Error ? e.message : String(e);
    showToast(`Could not remove the sender: ${msg}`, 'error');
  }
}

export async function updateCampaignDelayRange(
  campaignId: number,
  minDelay: number,
  maxDelay: number
) {
  try {
    const res = await fetch(`/api/campaigns/${campaignId}/delay-range`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ min_delay_secs: minDelay, max_delay_secs: maxDelay })
    });
    const data = await res.json();
    if (data.success) {
      showToast(`Delay range updated to ${minDelay}s – ${maxDelay}s`, 'success');
      await fetchCampaignDetails(campaignId);
    } else {
      showToast(data.error || 'Could not update delay range', 'error');
    }
  } catch (e: unknown) {
    const msg = e instanceof Error ? e.message : String(e);
    showToast(`Could not update the delay range: ${msg}`, 'error');
  }
}

export async function addRecipients(
  campaignId: number,
  recipients: Array<{ phone_number: string; display_name?: string }>
) {
  try {
    const res = await fetch(`/api/campaigns/${campaignId}/recipients`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ recipients })
    });
    const data = await res.json();
    if (data.success) {
      const added: number = data.added ?? 0;
      const invalid: number = data.invalid?.length ?? 0;
      const already = recipients.length - added - invalid;
      const parts = [`Added ${plural(added, 'recipient')}`];
      if (already > 0) parts.push(`${already} already in this campaign`);
      if (invalid > 0) parts.push(`${invalid} invalid`);
      showToast(parts.join('; '), 'success');
      await fetchCampaignDetails(campaignId);
      setActiveModal(null);
    } else {
      showToast(data.error || 'Could not add contacts', 'error');
    }
  } catch (e: unknown) {
    const msg = e instanceof Error ? e.message : String(e);
    showToast(`Could not add recipients: ${msg}`, 'error');
  }
}

export interface RecipientImportResult {
  added: number;
  invalid: ImportInvalidRow[];
  seeded: number;
}

export async function importCampaignRecipients(
  campaignId: number,
  recipients: Array<{
    phone_number: string;
    display_name?: string;
    custom_fields?: Record<string, string>;
  }>,
  defaultCountryCode?: string
): Promise<RecipientImportResult | null> {
  try {
    const res = await fetch(`/api/campaigns/${campaignId}/recipients`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        recipients,
        default_country_code: defaultCountryCode || undefined
      })
    });
    const data = await res.json();
    if (res.ok && data.success) {
      showToast(`Imported ${plural(data.added ?? 0, 'recipient')}`, 'success');
      await fetchCampaignDetails(campaignId);
      return { added: data.added ?? 0, invalid: data.invalid || [], seeded: data.seeded ?? 0 };
    }
    showToast(data.error || 'Could not import recipients', 'error');
  } catch (e: unknown) {
    const msg = e instanceof Error ? e.message : String(e);
    showToast(`Could not import recipients: ${msg}`, 'error');
  }
  return null;
}

export async function fetchCampaignCustomFields(campaignId: number): Promise<string[]> {
  try {
    const res = await fetch(`/api/campaigns/${campaignId}/custom-fields`);
    if (res.ok) {
      const data = await res.json();
      return Array.isArray(data.fields) ? data.fields : [];
    }
  } catch (e: unknown) {
    console.error(`Error fetching custom fields for campaign ${campaignId}`, e);
  }
  return [];
}

export async function deleteRecipient(campaignId: number, recipientId: number) {
  return deleteRecipients(campaignId, [recipientId]);
}

export async function deleteRecipients(campaignId: number, recipientIds: number[]) {
  if (recipientIds.length === 0) return;
  try {
    const res = await fetch(`/api/campaigns/${campaignId}/recipients/delete`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ recipient_id: recipientIds[0], recipient_ids: recipientIds })
    });
    const data = await res.json();
    if (data.success && data.deleted > 0) {
      showToast(
        recipientIds.length === 1
          ? 'Recipient removed'
          : `Removed ${plural(data.deleted, 'recipient')}`,
        'success'
      );
      await fetchCampaignDetails(campaignId);
    } else {
      showToast(data.error || 'Could not remove recipients', 'error');
    }
  } catch (e: unknown) {
    const msg = e instanceof Error ? e.message : String(e);
    showToast(`Could not remove the recipient: ${msg}`, 'error');
  }
}

export async function resendRecipient(campaignId: number, recipientId: number) {
  try {
    const res = await fetch(`/api/campaigns/${campaignId}/recipients/${recipientId}/resend`, {
      method: 'POST'
    });
    const data = await res.json();
    if (data.success) {
      showToast('Recipient requeued for delivery', 'success');
      await fetchCampaignDetails(campaignId);
    } else {
      showToast(data.error || 'Could not resend recipient', 'error');
    }
  } catch (e: unknown) {
    const msg = e instanceof Error ? e.message : String(e);
    showToast(`Could not resend the recipient: ${msg}`, 'error');
  }
}

export async function fetchCampaignAttachments(campaignId: number) {
  try {
    const res = await fetch(`/api/campaigns/${campaignId}/attachments`);
    if (res.ok) {
      const data = await res.json();
      setCampaignAttachments(data.attachments || []);
      setCampaignAttachment(data.attachment || null);
    }
  } catch (e) {
    console.error('Error fetching campaign attachments', e);
  }
}

export const fetchCampaignAttachment = fetchCampaignAttachments;

export async function uploadCampaignAttachments(
  campaignId: number,
  files: Array<{
    fileName: string;
    fileDataB64: string;
    mimeType: string;
    thumbnailDataB64?: string;
    sendAs?: 'media' | 'document';
  }>
) {
  try {
    const res = await fetch(`/api/campaigns/${campaignId}/attachments`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        files: files.map((f) => ({
          file_name: f.fileName,
          file_data: f.fileDataB64,
          mime_type: f.mimeType,
          thumbnail_data: f.thumbnailDataB64,
          send_as: f.sendAs
        }))
      })
    });
    const data = await res.json();
    if (data.success) {
      showToast(`Attached ${plural(files.length, 'file')} to campaign`, 'success');
      await fetchCampaignAttachments(campaignId);
      await fetchCampaignDetails(campaignId);
    } else {
      showToast(data.error || 'Could not upload attachments', 'error');
    }
  } catch (e) {
    const msg = e instanceof Error ? e.message : String(e);
    showToast(`Could not upload attachments: ${msg}`, 'error');
  }
}

export async function uploadCampaignAttachment(
  campaignId: number,
  fileName: string,
  fileDataB64: string,
  mimeType: string,
  thumbnailDataB64?: string
) {
  return uploadCampaignAttachments(campaignId, [
    { fileName, fileDataB64, mimeType, thumbnailDataB64 }
  ]);
}

export async function deleteCampaignAttachment(campaignId: number, fileName?: string) {
  try {
    const url = fileName
      ? `/api/campaigns/${campaignId}/attachments?name=${encodeURIComponent(fileName)}`
      : `/api/campaigns/${campaignId}/attachments`;
    const res = await fetch(url, { method: 'DELETE' });
    const data = await res.json();
    if (data.success) {
      showToast(fileName ? `Removed '${fileName}'` : 'Removed all attachments', 'info');
      await fetchCampaignAttachments(campaignId);
      await fetchCampaignDetails(campaignId);
    } else {
      showToast(data.error || 'Could not remove attachment', 'error');
    }
  } catch (e) {
    const msg = e instanceof Error ? e.message : String(e);
    showToast(`Could not remove the attachment: ${msg}`, 'error');
  }
}

export async function updateAttachmentMode(
  campaignId: number,
  fileName: string,
  sendAs: 'media' | 'document'
) {
  try {
    const res = await fetch(`/api/campaigns/${campaignId}/attachments/mode`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ file_name: fileName, send_as: sendAs })
    });
    const data = await res.json();
    if (data.success) {
      showToast(`Set '${fileName}' to ${sendAs === 'document' ? 'Document' : 'Media'}`, 'info');
      await fetchCampaignAttachments(campaignId);
      await fetchCampaignDetails(campaignId);
      return true;
    } else {
      showToast(data.error || 'Could not update attachment mode', 'error');
      return false;
    }
  } catch (e) {
    const msg = e instanceof Error ? e.message : String(e);
    showToast(`Could not update the attachment mode: ${msg}`, 'error');
    return false;
  }
}

export async function trimVideoAttachment(
  campaignId: number,
  fileName: string,
  startTime: number,
  endTime: number,
  mute = false,
  preserveHd = true
) {
  try {
    const controller = new AbortController();
    const timeoutId = setTimeout(() => controller.abort(), 40000);
    const res = await fetch(`/api/campaigns/${campaignId}/attachments/trim-video`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      signal: controller.signal,
      body: JSON.stringify({
        file_name: fileName,
        start_time: startTime,
        end_time: endTime,
        mute,
        preserve_hd: preserveHd
      })
    });
    clearTimeout(timeoutId);
    const data = await res.json();
    if (data.success) {
      showToast('Video trimmed', 'success');
      await fetchCampaignAttachments(campaignId);
      await fetchCampaignDetails(campaignId);
      return true;
    } else {
      showToast(data.error || 'Could not trim video', 'error');
      return false;
    }
  } catch (e) {
    const msg = e instanceof Error ? e.message : String(e);
    showToast(`Could not trim the video: ${msg}`, 'error');
    return false;
  }
}

export async function captureVideoFrame(
  campaignId: number,
  fileName: string,
  frameTime: number,
  asPhoto = false,
  imageData?: string
) {
  try {
    const res = await fetch(`/api/campaigns/${campaignId}/attachments/capture-frame`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        file_name: fileName,
        frame_time: frameTime,
        as_photo: asPhoto,
        image_data: imageData
      })
    });
    const data = await res.json();
    if (data.success) {
      showToast(
        asPhoto ? 'Captured frame as photo attachment' : 'Updated video thumbnail from frame',
        'success'
      );
      await fetchCampaignAttachments(campaignId);
      await fetchCampaignDetails(campaignId);
      return true;
    } else {
      showToast(data.error || 'Could not capture frame', 'error');
      return false;
    }
  } catch (e) {
    const msg = e instanceof Error ? e.message : String(e);
    showToast(`Could not capture the frame: ${msg}`, 'error');
    return false;
  }
}

export async function saveEditedPhoto(campaignId: number, fileName: string, dataUrl: string) {
  try {
    const base64Data = dataUrl.split(',')[1];
    if (!base64Data) throw new Error('Invalid image data');

    // Create thumbnail
    const canvas = document.createElement('canvas');
    canvas.width = 120;
    canvas.height = 120;
    const ctx = canvas.getContext('2d');
    const img = new window.Image();
    img.src = dataUrl;
    await new Promise((r) => {
      img.onload = r;
      setTimeout(r, 2000);
    });
    ctx?.drawImage(img, 0, 0, 120, 120);
    const thumbB64 = canvas.toDataURL('image/jpeg', 0.8).split(',')[1];

    const res = await fetch(`/api/campaigns/${campaignId}/attachments`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        file_name: fileName,
        file_data: base64Data,
        mime_type: 'image/jpeg',
        send_as: 'media',
        thumbnail_data: thumbB64
      })
    });
    const data = await res.json();
    if (data.success) {
      showToast('Photo saved', 'success');
      await fetchCampaignAttachments(campaignId);
      await fetchCampaignDetails(campaignId);
      return true;
    } else {
      showToast(data.error || 'Could not save photo', 'error');
      return false;
    }
  } catch (e) {
    const msg = e instanceof Error ? e.message : String(e);
    showToast(`Could not save the photo: ${msg}`, 'error');
    return false;
  }
}

export async function setActiveAccount(id: string) {
  // Optimistically mark account active for immediate UI transition
  setAccounts((prev) =>
    prev.map((a) => ({
      ...a,
      is_active: a.account_id === id
    }))
  );

  try {
    const res = await fetch(`/api/accounts/${encodeURIComponent(id)}/set-active`, {
      method: 'POST'
    });
    const data = await res.json();
    if (data.success) {
      showToast(`Active account switched to '${id}'`, 'success');
      await fetchAccounts();
    } else {
      showToast(data.error || 'Could not switch active account', 'error');
      await fetchAccounts();
    }
  } catch (e: unknown) {
    const msg = e instanceof Error ? e.message : String(e);
    showToast(`Could not set the active account: ${msg}`, 'error');
    await fetchAccounts();
  }
}

export async function removeAccount(id: string) {
  try {
    const res = await fetch(`/api/accounts/${encodeURIComponent(id)}/remove`, { method: 'POST' });
    const data = await res.json();
    if (data.success) {
      showToast(`Account '${id}' removed`, 'success');
      setAccounts((prev) => prev.filter((a) => a.account_id !== id));
      if (typeof window !== 'undefined') {
        try {
          const rem = accounts().filter((a) => a.account_id !== id);
          if (rem.length > 0) {
            localStorage.setItem('wasche_cached_accounts', JSON.stringify(rem));
          } else {
            localStorage.removeItem('wasche_cached_accounts');
          }
        } catch {}
      }
      await fetchAccounts();
    } else {
      showToast(data.error || 'Could not remove account', 'error');
    }
  } catch (e: unknown) {
    const msg = e instanceof Error ? e.message : String(e);
    showToast(`Could not remove the account: ${msg}`, 'error');
  }
}

export async function renameAccount(oldId: string, newId: string) {
  // The daemon can wait for chat history that the phone is sending.
  showToast(`Renaming '${oldId}'…`, 'info');
  try {
    const res = await fetch(`/api/accounts/${encodeURIComponent(oldId)}/rename`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ new_id: newId })
    });
    const data = await res.json();
    if (data.success) {
      showToast(`Account renamed to '${newId}'`, 'success');
      await fetchAccounts();
    } else {
      showToast(data.error || 'Could not rename account', 'error');
    }
  } catch (e: unknown) {
    const msg = e instanceof Error ? e.message : String(e);
    showToast(`Could not rename the account: ${msg}`, 'error');
  }
}

/**
 * Starts pairing again for a new QR code. With `onlyUnlinked` the daemon leaves an account alone
 * that has a login, also one from a moment ago, and answers `reset: false`.
 */
export async function resetPairing(
  accountId: string,
  onlyUnlinked: boolean
): Promise<{ reset?: boolean; error?: string }> {
  const res = await fetch(`/api/accounts/${encodeURIComponent(accountId)}/reset-pairing`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ only_unlinked: onlyUnlinked })
  });
  const data = await res.json();
  return res.ok ? data : { error: data.error || 'Could not reset the pairing' };
}

/** Asks before a linked number is unlinked, then opens the window that links it again. */
export function confirmPairingReset(accountId: string, linkWith: 'qr' | 'pair_phone' = 'qr') {
  const [code, use] =
    linkWith === 'qr' ? ['QR code', 'scan the new code with'] : ['pairing code', 'enter it on'];
  setActiveModal({
    type: 'confirm',
    title: 'Unlink this number?',
    message: `'${accountId}' is linked to a WhatsApp number. A new ${code} deletes this login from Wasche: the account stays offline until you ${use} the phone. Its chats and campaigns stay.`,
    confirmLabel: `Unlink and get a new ${code}`,
    onConfirm: async () => {
      try {
        const { error } = await resetPairing(accountId, false);
        if (error) showToast(error, 'error');
        else setActiveModal({ type: linkWith, accountId });
      } catch (e: unknown) {
        const msg = e instanceof Error ? e.message : String(e);
        showToast(`Could not reset the pairing: ${msg}`, 'error');
      }
    }
  });
}

export interface SendAttachment {
  file_name: string;
  file_data: string;
  mime_type: string;
  send_as: 'media' | 'document';
  thumbnail_data?: string;
}

interface SendResponse {
  success?: boolean;
  error?: string;
  code?: string;
  reason?: ChatSendBlockReason;
}

/** Error bodies are not always JSON (proxies, crashes); callers fall back to the HTTP status. */
async function readJsonBody<T extends object>(res: Response): Promise<Partial<T>> {
  try {
    return JSON.parse(await res.text());
  } catch {
    return {};
  }
}

/** `POST /api/messages/send`; the caption is the message on the first attachment. */
async function postMessageSend(
  recipient: string,
  accountId: string,
  message: string,
  attachments: SendAttachment[] | null | undefined
) {
  const res = await fetch('/api/messages/send', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({
      recipient,
      jid: recipient,
      account_id: accountId,
      message,
      attachments: attachments || [],
      attachment: attachments?.[0] || null
    })
  });
  return { res, data: await readJsonBody<SendResponse>(res) };
}

export async function sendDirectMessage(
  jid: string,
  accountId: string,
  message: string,
  attachments?: SendAttachment[] | null
) {
  try {
    const { res, data } = await postMessageSend(jid, accountId, message, attachments);
    // Name the recipient by its (masked) number; a JID's user part is the number.
    const user = jid.endsWith('@s.whatsapp.net') ? jid.split('@')[0] : jid;
    const to = phoneText(user.includes('@') || user.startsWith('+') ? user : `+${user}`);
    if (res.ok && data.success) {
      const count = attachments?.length ?? 0;
      showToast(
        count > 0
          ? `Sent ${count} attachment${count === 1 ? '' : 's'} to ${to} from ${accountId}`
          : `Message sent to ${to} from ${accountId}`,
        'success'
      );
      setActiveModal(null);
    } else {
      showToast(`Could not send to ${to}: ${data.error || `HTTP ${res.status}`}`, 'error');
    }
  } catch (e: unknown) {
    const msg = e instanceof Error ? e.message : String(e);
    showToast(`Could not send the message: ${msg}`, 'error');
  }
}

const fullSyncApi = (accountId: string) =>
  `/api/accounts/${encodeURIComponent(accountId)}/history/full-sync`;

/** The account's latest full history sync request; `null` when there is none. */
export async function fetchFullHistorySync(accountId: string): Promise<FullHistorySync | null> {
  const res = await fetch(fullSyncApi(accountId));
  const data = await res.json();
  if (!res.ok) throw new Error(data.error || `HTTP ${res.status}`);
  return data.request ?? null;
}

/** The history the account's phone is sending, or sent last; `null` when none came yet. */
export async function fetchHistorySyncProgress(accountId: string): Promise<HistorySyncRun | null> {
  const res = await fetch(`/api/accounts/${encodeURIComponent(accountId)}/history/progress`);
  const data = await res.json();
  if (!res.ok) throw new Error(data.error || `HTTP ${res.status}`);
  return data.progress ?? null;
}

/** Asks the account's phone for the history of every chat over `days` days from `from` (unix seconds). */
export async function requestFullHistorySync(
  accountId: string,
  from: number,
  days: number
): Promise<FullHistorySync> {
  const res = await fetch(fullSyncApi(accountId), {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ from, days })
  });
  const data = await res.json();
  if (!res.ok) throw new Error(data.error || `HTTP ${res.status}`);
  return data.request;
}

/**
 * Sets how many days of history the account's phone is asked for when linked. An unlinked
 * account restarts pairing so its next QR or code carries it; `linked` means it applies when the
 * number is linked again.
 */
export async function setLinkHistoryDays(
  accountId: string,
  days: number
): Promise<{ days: number; linked: boolean }> {
  const res = await fetch(`/api/accounts/${encodeURIComponent(accountId)}/link-history`, {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ days })
  });
  const data = await res.json();
  if (!res.ok) throw new Error(data.error || `HTTP ${res.status}`);
  await fetchAccounts();
  return data;
}

export async function syncContacts() {
  try {
    const res = await fetch('/api/contacts/sync', { method: 'POST' });
    const data = await res.json();
    if (data.success) {
      showToast('Syncing contacts…', 'success');
      setTimeout(() => Promise.all([refreshContactsView(), fetchContactGroups()]), 1200);
    } else {
      showToast(data.error || 'Could not sync contacts', 'error');
    }
  } catch (e: unknown) {
    const msg = e instanceof Error ? e.message : String(e);
    showToast(`Could not sync contacts: ${msg}`, 'error');
  }
}

export async function updateContactName(jid: string, name: string): Promise<boolean> {
  try {
    const res = await fetch(`/api/contacts/${encodeURIComponent(jid)}`, {
      method: 'PUT',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ name })
    });
    const data = await res.json();
    if (res.ok && data.success !== false) {
      showToast('Contact name updated', 'success');
      const trimmed = name.trim();
      const firstName = trimmed.split(/\s+/)[0] || trimmed;
      setContacts((prev) =>
        prev.map((c) => {
          if (c.jid === jid || c.id === jid || c.phone_number === jid) {
            return {
              ...c,
              full_name: trimmed,
              first_name: firstName
            };
          }
          return c;
        })
      );
      return true;
    } else {
      showToast(data.error || 'Could not update contact name', 'error');
      return false;
    }
  } catch (e: unknown) {
    const msg = e instanceof Error ? e.message : String(e);
    showToast(`Could not update the contact: ${msg}`, 'error');
    return false;
  }
}

// ── Chats (group and personal WhatsApp chats of the linked numbers; not contact groups) ──

/** One chat as seen by one linked number. */
export interface ChatRef {
  accountId: string;
  jid: string;
}

export const sameChat = (a: ChatRef | null, b: ChatRef | null) =>
  !!a && !!b && a.accountId === b.accountId && a.jid === b.jid;

/** Group JIDs end in `@g.us`; every other chat on the page is with one person. */
export const chatKindOf = (jid: string): ChatKind => (jid.endsWith('@g.us') ? 'group' : 'personal');

/** Identity of a chat for maps and keyed lists. */
export const chatKey = (ref: ChatRef) => `${ref.accountId}\n${ref.jid}`;

const isChatRef = (v: unknown): v is ChatRef =>
  !!v &&
  typeof (v as ChatRef).accountId === 'string' &&
  typeof (v as ChatRef).jid === 'string' &&
  !!(v as ChatRef).accountId &&
  !!(v as ChatRef).jid;

/** Where the Chats page is: the shown list and the focused pane's chat. */
export interface ChatsLocation {
  kind: ChatKind;
  chat: ChatRef | null;
}

/**
 * Reads `/chats?kind=…&account=…&jid=…`: `kind` names the shown list (when absent or unknown,
 * the chat's own kind, else Groups); `account` and `jid` name the focused pane's chat.
 */
export function chatsLocationFromUrl(): ChatsLocation {
  if (typeof window === 'undefined') return { kind: 'group', chat: null };
  const params = new URLSearchParams(window.location.search);
  const accountId = params.get('account');
  const jid = params.get('jid');
  const chat = accountId && jid ? { accountId, jid } : null;
  const kind = params.get('kind');
  return {
    kind: kind === 'group' || kind === 'personal' ? kind : chat ? chatKindOf(chat.jid) : 'group',
    chat
  };
}

const chatApi = (ref: ChatRef) =>
  `/api/chats/${encodeURIComponent(ref.accountId)}/${encodeURIComponent(ref.jid)}`;

export const chatAvatarUrl = (ref: ChatRef) => `${chatApi(ref)}/avatar-image`;
/** A stored message's attachment (`media`) or preview picture (`preview`), downloaded once. */
export const chatMediaUrl = (ref: ChatRef, messageId: string, kind: 'media' | 'preview') =>
  `${chatApi(ref)}/messages/${encodeURIComponent(messageId)}/${kind}`;

const MESSAGE_PAGE = 50;
/**
 * Most messages a pane keeps loaded. Paging past it drops pages from the far end, so up to three
 * panes stay cheap however long a chat's history is.
 */
const MESSAGE_WINDOW = 400;
/** New rows polled in at the live end may grow the window this far past the cap before it trims. */
const MESSAGE_WINDOW_SLACK = MESSAGE_PAGE;
/** How long "waiting for phone" lasts before the sync request counts as unanswered. */
const HISTORY_SYNC_TIMEOUT_MS = 90_000;

export type HistorySyncState =
  | { status: 'idle' }
  | { status: 'requesting' }
  | { status: 'waiting'; anchorMs: number; since: number }
  /** The phone answered with `received` older messages. */
  | { status: 'delivered'; received: number }
  /** The phone answered with nothing; `reason` is what it says is left. */
  | { status: 'empty'; reason: ChatHistorySync['status'] }
  | { status: 'no_anchor' }
  | { status: 'offline' }
  | { status: 'timeout' }
  | { status: 'error'; message: string };

export const [groupChats, setGroupChats] = createSignal<GroupChat[]>([]);
/** Newest message first. */
export const [personalChats, setPersonalChats] = createSignal<PersonalChat[]>([]);
/** False until the first list request settles, so the view can tell "loading" from "none". */
export const [chatsLoaded, setChatsLoaded] = createSignal(false);
export const [chatsRefreshing, setChatsRefreshing] = createSignal(false);
/** Each list's filter, kept while the other list is shown. */
export const [chatFilters, setChatFilters] = createSignal<Record<ChatKind, string>>({
  group: '',
  personal: ''
});
/** Each list's Unread filter: only chats with unread messages or marked unread. */
export const [chatUnreadOnly, setChatUnreadOnly] = createSignal<Record<ChatKind, boolean>>({
  group: false,
  personal: false
});

/** A chat's entry in the loaded lists (unread state, names); undefined until listed. */
export function chatListEntry(ref: ChatRef): Chat | undefined {
  const list: Chat[] = chatKindOf(ref.jid) === 'group' ? groupChats() : personalChats();
  return list.find((c) => c.account_id === ref.accountId && c.jid === ref.jid);
}

/**
 * First incoming message after the read point (a null read point: the first incoming one).
 * Reactions and system rows do not count as unread, as on WhatsApp and in `unread_count`.
 */
export function firstUnreadMessage(
  rows: readonly ChatMessage[],
  readUpto: number | null
): ChatMessage | undefined {
  return rows.find(
    (m) =>
      !m.from_me &&
      m.kind !== 'reaction' &&
      m.kind !== 'system' &&
      (readUpto === null || m.timestamp_ms > readUpto)
  );
}

/**
 * The window shows where the unread messages start: it reaches back to the read point, or holds
 * the start of the chat. Otherwise its first incoming message is not the first unread one.
 */
export function unreadStartKnown(
  rows: readonly ChatMessage[],
  readUpto: number | null,
  moreBefore: boolean
): boolean {
  return !moreBefore || (readUpto !== null && !!rows[0] && rows[0].timestamp_ms <= readUpto);
}

const errorText = (e: unknown) => (e instanceof Error ? e.message : String(e));

type MessagePageQuery = {
  before?: number;
  after?: number;
  /** A message id to centre the page on. */
  around?: string;
  /** A unix ms time to centre the page on. */
  aroundMs?: number;
  limit?: number;
};

/** `missing`: `around` named a message that is not stored. */
async function fetchMessagePage(
  ref: ChatRef,
  query: MessagePageQuery
): Promise<ChatMessagePage | 'missing' | null> {
  const params = new URLSearchParams({ limit: String(query.limit ?? MESSAGE_PAGE) });
  if (query.before !== undefined) params.set('before', String(query.before));
  if (query.after !== undefined) params.set('after', String(query.after));
  if (query.around !== undefined) params.set('around', query.around);
  if (query.aroundMs !== undefined) params.set('around_ms', String(query.aroundMs));
  const res = await fetch(`${chatApi(ref)}/messages?${params}`);
  if (res.status === 404 && query.around !== undefined) return 'missing';
  if (!res.ok) return null;
  const data = await readJsonBody<Partial<ChatMessagePage>>(res);
  const hasMore = !!data.has_more;
  return {
    messages: data.messages || [],
    has_more: hasMore,
    has_more_before: data.has_more_before ?? hasMore,
    has_more_after: !!data.has_more_after,
    anchor_id: typeof data.anchor_id === 'number' ? data.anchor_id : undefined,
    history_sync: data.history_sync ?? null,
    now_ms: typeof data.now_ms === 'number' ? data.now_ms : undefined
  };
}

/** Where a pane's message list should scroll once the rows it names have rendered. */
type MessagePlace =
  /** A jumped-to message: centred and flashed, with `query`'s words marked in it when given. */
  | { kind: 'message'; id: number; query?: string }
  /** The first message of a chosen day: scrolled to the top with its date. */
  | { kind: 'date'; id: number }
  /** The first unread message, with the unread divider above it: scrolled to the top. */
  | { kind: 'unread'; id: number }
  /** The latest messages: pinned to the bottom. */
  | { kind: 'bottom' };
/** `seq` tells a new request from one already handled. */
export type MessageScrollTarget = MessagePlace & { seq: number };

/**
 * One open chat's loaded state: details, a bounded window of messages and history sync. Each pane
 * owns one; once the pane closes or shows another chat the session is closed and answers that
 * arrive later are dropped, so a response never lands in another pane.
 */
export interface ChatSession {
  readonly ref: ChatRef;
  readonly detail: Accessor<ChatDetail | null>;
  readonly detailLoading: Accessor<boolean>;
  /** Set when the details could not be loaded and nothing is cached. */
  readonly detailError: Accessor<string | null>;
  /** The loaded window of messages, oldest first, at most `MESSAGE_WINDOW` long. */
  readonly messages: Accessor<ChatMessage[]>;
  /** More stored messages exist before the oldest loaded one. */
  readonly hasMoreBefore: Accessor<boolean>;
  /** More stored messages exist after the newest loaded one: the window is not at the live end. */
  readonly hasMoreAfter: Accessor<boolean>;
  /** False until the first page arrived. */
  readonly messagesLoaded: Accessor<boolean>;
  readonly olderLoading: Accessor<boolean>;
  readonly newerLoading: Accessor<boolean>;
  /** A jump (to a message, a date or the latest) is loading. */
  readonly jumpLoading: Accessor<boolean>;
  /** Messages that arrived since the window left the live end. */
  readonly newSinceLeft: Accessor<number>;
  readonly scrollTarget: Accessor<MessageScrollTarget | null>;
  readonly historySync: Accessor<HistorySyncState>;
  /**
   * A message's delivery status, group receipts and HD file, with the changes polled since its
   * row loaded applied.
   */
  readState(m: ChatMessage): Pick<ChatMessage, 'status' | 'receipts' | 'hd'>;
  /** Details (group metadata and members, or the person's contact info); `refresh` asks WhatsApp. */
  fetchDetail(refresh?: boolean): Promise<void>;
  /** Pages one step back through the stored history; past the cap the newest page drops. */
  loadOlder(): Promise<void>;
  /** Pages one step forward; past the cap the oldest page drops. */
  loadNewer(): Promise<void>;
  /** Replaces the window with the newest page and scrolls to the bottom. */
  loadLatest(): Promise<void>;
  /**
   * Shows a stored message: scrolls to it if loaded, else loads the page around it. `query` (a
   * search's text) has its words marked in the message while it flashes.
   */
  jumpToMessage(messageId: string, query?: string): Promise<void>;
  /** Loads the page around `dayStartMs` and scrolls to the first message on or after it. */
  jumpToDate(dayStartMs: number): Promise<void>;
  /** At the live end appends new rows; elsewhere only counts them. */
  pollMessages(): Promise<void>;
  /** After a send: follows the sent row, reloading the latest page if the window is elsewhere. */
  showSent(): Promise<void>;
  /** Asks the linked phone for older messages (on-demand history sync). */
  requestHistorySync(): Promise<void>;
  /** The background poll: new rows, a pending history sync, and the account's connection. */
  tick(): Promise<void>;
  /** The own message the composer is editing; null while it writes a new one. */
  readonly editing: Accessor<ChatMessage | null>;
  startEdit(m: ChatMessage): void;
  cancelEdit(): void;
  /** Replaces an own message's text or caption: shown at once, put back if WhatsApp refuses. */
  editMessage(m: ChatMessage, text: string): Promise<void>;
  /**
   * Deletes a message for everyone (its content is erased here) or for me (its row goes):
   * shown at once, put back if WhatsApp refuses.
   */
  deleteMessage(m: ChatMessage, scope: MessageDeleteScope): Promise<void>;
  close(): void;
}

/** The tick state of an own message, and whether a photo or video has its HD file. */
type ReadState = Pick<ChatMessage, 'status' | 'receipts' | 'hd'>;

/**
 * How far back each `changed_since` poll reaches before the last answer: a change stamped just
 * before the answer's clock but committed after it would otherwise never be returned. Changes
 * seen twice are harmless.
 */
const READ_CHANGES_OVERLAP_MS = 10_000;

/** How long after sending WhatsApp lets a message be deleted for everyone: about 60 hours. */
export const DELETE_FOR_EVERYONE_MS = 60 * 60 * 60_000;
/** How long after sending WhatsApp lets a text or caption be edited. */
export const EDIT_WINDOW_MS = 15 * 60_000;

export type MessageDeleteScope = 'everyone' | 'me';

/** The row as a delete for everyone leaves it: no text, media, quote or link, same kind. */
function erased(m: ChatMessage, by: 'sender' | 'admin'): ChatMessage {
  return {
    ...m,
    deleted: by,
    body: null,
    file_name: null,
    mime_type: null,
    thumbnail: null,
    quoted_id: null,
    quoted_sender: null,
    quoted_sender_name: null,
    quoted_body: null,
    link: null
  };
}

/**
 * `m` holds later content than the loaded `row`: a delete, or a later edit. A deleted row stays
 * deleted, so a late or overlapping poll never brings content back.
 */
function laterContent(row: ChatMessage, m: ChatMessage): boolean {
  if (row.deleted) return false;
  return !!m.deleted || (m.edited_ms ?? 0) > (row.edited_ms ?? 0);
}

/** `m`'s content with the further tick state of `m` and `row`: ticks never go back. */
function withTicks(m: ChatMessage, row: ChatMessage): ChatMessage {
  const ticks = furtherReadState(row, m);
  return ticks === m ? m : { ...m, status: ticks.status, receipts: ticks.receipts, hd: ticks.hd };
}

/** A refused delete or edit in plain words, from the daemon's error code. */
function messageActionError(
  action: 'delete' | 'edit',
  ref: ChatRef,
  status: number,
  data: { error?: string; code?: string }
): string {
  switch (data.code) {
    case 'offline':
      return `${ref.accountId} is offline. Reconnect it on the Devices page.`;
    case 'too_old':
      return action === 'edit'
        ? 'Messages can only be edited for 15 minutes after sending.'
        : 'Messages can only be deleted for everyone for 60 hours after sending.';
    case 'not_allowed':
      return action === 'edit'
        ? 'Only your own text messages and captions can be edited.'
        : 'Only its sender or a group admin can delete it for everyone.';
  }
  if (status === 404) return 'It is no longer stored here.';
  return data.error || `HTTP ${status}`;
}

type MessageActionResult =
  | { ok: true; message: ChatMessage | null }
  | { ok: false; error: string; offline: boolean };

/** `POST …/messages/{id}/delete` or `…/edit`; the updated message when the daemon sends one. */
async function postMessageAction(
  ref: ChatRef,
  m: ChatMessage,
  action: 'delete' | 'edit',
  body: { scope: MessageDeleteScope } | { text: string }
): Promise<MessageActionResult> {
  try {
    const res = await fetch(
      `${chatApi(ref)}/messages/${encodeURIComponent(m.message_id)}/${action}`,
      {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(body)
      }
    );
    const data = await readJsonBody<{ message: ChatMessage; error: string; code: string }>(res);
    if (res.ok) return { ok: true, message: data.message ?? null };
    return {
      ok: false,
      error: messageActionError(action, ref, res.status, data),
      offline: data.code === 'offline'
    };
  } catch (e: unknown) {
    return { ok: false, error: errorText(e), offline: false };
  }
}

/** Status order; as on the daemon, `error` only replaces pending or sent. */
const STATUS_RANK: Record<MessageStatus, number> = {
  pending: 1,
  sent: 2,
  error: 2.5,
  delivered: 3,
  read: 4,
  played: 5
};

const receiptsWeight = (r: MessageReceipts | null | undefined) =>
  r ? r.delivered + r.read + r.played : -1;

/**
 * `a`, or `b` when it is further along (status, then receipt counts); polls can arrive late.
 * An HD file either one knows of stays: a message never loses it.
 */
function furtherReadState<T extends ReadState>(a: T, b: ReadState): T | ReadState {
  const ra = a.status ? STATUS_RANK[a.status] : 0;
  const rb = b.status ? STATUS_RANK[b.status] : 0;
  const further =
    rb !== ra ? (rb > ra ? b : a) : receiptsWeight(b.receipts) > receiptsWeight(a.receipts) ? b : a;
  return !further.hd && (a.hd || b.hd) ? { ...further, hd: true } : further;
}

/** Page rows (newest first) as oldest first, without rows the window already holds. */
function freshRows(page: ChatMessage[], held: ReadonlySet<number>): ChatMessage[] {
  const out: ChatMessage[] = [];
  for (let i = page.length - 1; i >= 0; i--) if (!held.has(page[i].id)) out.push(page[i]);
  return out;
}

/**
 * Ids of the rows at one end of the window that share its edge timestamp: a page asked for with
 * `before: edge + 1` or `after: edge - 1` repeats exactly these, so only they are checked.
 */
function edgeIds(rows: ChatMessage[], end: 'start' | 'end'): Set<number> {
  const ids = new Set<number>();
  if (rows.length === 0) return ids;
  if (end === 'start') {
    const edge = rows[0].timestamp_ms;
    for (let i = 0; i < rows.length && rows[i].timestamp_ms === edge; i++) ids.add(rows[i].id);
  } else {
    const edge = rows[rows.length - 1].timestamp_ms;
    for (let i = rows.length - 1; i >= 0 && rows[i].timestamp_ms === edge; i--) ids.add(rows[i].id);
  }
  return ids;
}

/**
 * Opens a session and starts loading the chat's details and its newest messages, or the
 * messages around `messageId` when given.
 */
function createChatSession(ref: ChatRef, messageId?: string): ChatSession {
  let alive = true;
  // Signal reads lag writes until the flush, so the window and its in-flight requests are also
  // kept in plain variables that answer synchronous reads (scroll bursts, back-to-back pages).
  let rows: ChatMessage[] = [];
  let moreBefore = false;
  let moreAfter = false;
  let olderInFlight = false;
  let newerInFlight = false;
  /** Bumped when the window is replaced: pages asked for before then are dropped. */
  let generation = 0;
  let liveNewestMs: number | null = null;
  let targetSeq = 0;
  /** Server clock of the last answer that status changes are known up to; null on old daemons. */
  let changesSeenMs: number | null = null;
  const [detail, setDetail] = createSignal<ChatDetail | null>(null);
  const [detailLoading, setDetailLoading] = createSignal(false);
  const [detailError, setDetailError] = createSignal<string | null>(null);
  const [messages, setMessages] = createSignal<ChatMessage[]>([]);
  const [hasMoreBefore, setHasMoreBefore] = createSignal(false);
  const [hasMoreAfter, setHasMoreAfter] = createSignal(false);
  const [messagesLoaded, setMessagesLoaded] = createSignal(false);
  const [olderLoading, setOlderLoading] = createSignal(false);
  const [newerLoading, setNewerLoading] = createSignal(false);
  const [jumpLoading, setJumpLoading] = createSignal(false);
  const [newSinceLeft, setNewSinceLeft] = createSignal(0);
  const [scrollTarget, setScrollTarget] = createSignal<MessageScrollTarget | null>(null);
  const [historySync, setHistorySync] = createSignal<HistorySyncState>({ status: 'idle' });
  /**
   * Status, receipts and HD files that changed after their row loaded, by row id. Also holds
   * changes of rows newer than the window, which polled changes can name before the row itself
   * arrives.
   */
  const [readChanges, setReadChanges] = createSignal<ReadonlyMap<number, ReadState>>(new Map());
  /** The row's state, or a polled change when that one is further along. */
  const readState = (m: ChatMessage): ReadState => {
    const change = readChanges().get(m.id);
    return change ? furtherReadState(m, change) : m;
  };
  /**
   * Rows deleted for me, here or on another device. A page already in flight when the row went
   * still holds it, so the window keeps them out. Row ids are never reused.
   */
  const gone = new Set<number>();
  const [editing, setEditing] = createSignal<ChatMessage | null>(null);

  const newestMs = (list: ChatMessage[]) => list[list.length - 1]?.timestamp_ms ?? 0;

  /**
   * Publishes the window. At the live end it remembers the newest stored time; leaving it keeps
   * that time, so polling can count what arrives afterwards.
   */
  function commit(next: ChatMessage[], before: boolean, after: boolean) {
    if (gone.size > 0) next = next.filter((m) => !gone.has(m.id));
    if (!after) {
      liveNewestMs = newestMs(next);
      setNewSinceLeft(0);
    } else if (!moreAfter && rows.length > 0) {
      liveNewestMs = Math.max(newestMs(rows), newestMs(next));
    }
    rows = next;
    moreBefore = before;
    moreAfter = after;
    setMessages(next);
    setHasMoreBefore(before);
    setHasMoreAfter(after);
  }

  /**
   * Starts the `changed_since` clock at the first page that carries the server's: rows paged in
   * before it came from a daemon without read state, so no change of theirs is missed. Any page
   * counts, so a daemon upgraded under an open pane starts polling ticks without a reload.
   */
  function startChangesClock(page: ChatMessagePage) {
    if (changesSeenMs === null && page.now_ms !== undefined) changesSeenMs = page.now_ms;
  }

  /** Replaces the window with a page; pages asked for before it no longer apply. */
  function replace(page: ChatMessagePage) {
    generation++;
    // The new rows are at least as fresh as any change polled before.
    if (readChanges().size > 0) setReadChanges(new Map());
    startChangesClock(page);
    commit(freshRows(page.messages, new Set()), page.has_more_before, page.has_more_after);
  }

  /** Puts `next` in place of its row when the row is still `expected` (any row without it). */
  function swapRow(next: ChatMessage, expected?: ChatMessage) {
    const i = rows.findIndex((r) => r.id === next.id);
    if (i < 0 || (expected && rows[i] !== expected)) return;
    const list = rows.slice();
    list[i] = next;
    commit(list, moreBefore, moreAfter);
  }

  /** Takes rows out of the window for good; editing one of them stops. */
  function dropRows(ids: Iterable<number>) {
    for (const id of ids) gone.add(id);
    const ed = editing();
    if (ed && gone.has(ed.id)) setEditing(null);
    if (rows.some((r) => gone.has(r.id))) commit(rows, moreBefore, moreAfter);
  }

  /** Puts a row dropped here back in its place, if the window still covers its time. */
  function restoreRow(m: ChatMessage) {
    gone.delete(m.id);
    if (rows.some((r) => r.id === m.id)) return;
    const first = rows[0];
    const last = rows[rows.length - 1];
    if (
      !first ||
      (moreBefore && m.timestamp_ms < first.timestamp_ms) ||
      (moreAfter && m.timestamp_ms > last.timestamp_ms)
    ) {
      return;
    }
    let i = rows.findIndex(
      (r) => r.timestamp_ms > m.timestamp_ms || (r.timestamp_ms === m.timestamp_ms && r.id > m.id)
    );
    if (i < 0) i = rows.length;
    commit([...rows.slice(0, i), m, ...rows.slice(i)], moreBefore, moreAfter);
  }

  async function editMessage(m: ChatMessage, text: string) {
    setEditing(null);
    const before = rows.find((r) => r.id === m.id);
    const shown = before ? { ...before, body: text, edited_ms: Date.now() } : null;
    if (shown) swapRow(shown);
    const result = await postMessageAction(ref, m, 'edit', { text });
    if (!alive) return;
    if (result.ok) {
      const row = rows.find((r) => r.id === m.id);
      if (result.message && row) swapRow(withTicks(result.message, row));
      return;
    }
    if (before && shown) swapRow(before, shown);
    showToast(`Could not edit the message: ${result.error}`, 'error');
    if (result.offline) fetchDetail();
  }

  async function deleteMessage(m: ChatMessage, scope: MessageDeleteScope) {
    const before = rows.find((r) => r.id === m.id);
    if (editing()?.id === m.id) setEditing(null);
    let shown: ChatMessage | null = null;
    if (scope === 'me') {
      dropRows([m.id]);
    } else if (before) {
      shown = erased(before, before.from_me ? 'sender' : 'admin');
      swapRow(shown);
    }
    const result = await postMessageAction(ref, m, 'delete', { scope });
    if (!alive) return;
    if (result.ok) {
      const row = rows.find((r) => r.id === m.id);
      if (scope === 'everyone' && result.message && row) swapRow(withTicks(result.message, row));
      return;
    }
    if (scope === 'me') {
      if (before) restoreRow(before);
      else gone.delete(m.id);
    } else if (before && shown) {
      swapRow(before, shown);
    }
    showToast(`Could not delete the message: ${result.error}`, 'error');
    if (result.offline) fetchDetail();
  }

  const target = (place: MessagePlace) => setScrollTarget({ ...place, seq: ++targetSeq });

  /** The latest jump; an earlier one that settles later leaves the loading state alone. */
  let jumpId = 0;
  const startJump = () => {
    generation++;
    setJumpLoading(true);
    return { gen: generation, id: ++jumpId };
  };
  const endJump = (id: number) => {
    if (alive && id === jumpId) setJumpLoading(false);
  };

  async function fetchDetail(refresh = false) {
    setDetailLoading(true);
    try {
      const res = await fetch(`${chatApi(ref)}${refresh ? '?refresh=1' : ''}`);
      const data = await readJsonBody<ChatDetail & { error: string }>(res);
      if (!alive) return;
      if (res.ok) {
        const loaded = data as ChatDetail;
        setDetail(loaded);
        setDetailError(null);
        if (refresh && loaded.kind === 'group' && loaded.fetch_error) {
          showToast(`Showing cached details: ${loaded.fetch_error}`, 'error');
        }
      } else if (detail() && refresh) {
        showToast(`Could not refresh the chat: ${data.error || `HTTP ${res.status}`}`, 'error');
      } else {
        setDetailError(data.error || `HTTP ${res.status}`);
      }
    } catch (e: unknown) {
      if (!alive) return;
      if (detail()) showToast(`Could not refresh the chat: ${errorText(e)}`, 'error');
      else setDetailError(errorText(e));
    } finally {
      if (alive) setDetailLoading(false);
    }
  }

  /** Replaces the window with a page, then scrolls to the place `placeIn` picks in it. */
  async function loadPage(query: MessagePageQuery, placeIn: () => MessagePlace) {
    const jump = startJump();
    try {
      const page = await fetchMessagePage(ref, query);
      if (!alive || jump.gen !== generation || !page || page === 'missing') return;
      replace(page);
      target(placeIn());
    } catch (e: unknown) {
      if (!alive) return;
      if (messagesLoaded())
        showToast(`Could not load the latest messages: ${errorText(e)}`, 'error');
      else console.error('Error fetching chat messages', e);
    } finally {
      if (alive) setMessagesLoaded(true);
      endJump(jump.id);
    }
  }

  const loadLatest = () => loadPage({}, () => ({ kind: 'bottom' }));

  /**
   * Opens at the unread divider: from the newest page when the unread messages fit in it, else
   * from the page around the read point. Opening never marks the chat read.
   */
  function loadAtUnread(chat: Chat) {
    const readUpto = chat.read_upto_ms ?? null;
    const far = readUpto !== null && (chat.unread_count ?? 0) > MESSAGE_PAGE - 10;
    return loadPage(far ? { aroundMs: readUpto } : {}, () => {
      const first = firstUnreadMessage(rows, readUpto);
      return first && unreadStartKnown(rows, readUpto, moreBefore)
        ? { kind: 'unread', id: first.id }
        : { kind: 'bottom' };
    });
  }

  async function loadOlder() {
    const oldest = rows[0];
    if (!oldest || olderInFlight) return;
    olderInFlight = true;
    const gen = generation;
    setOlderLoading(true);
    try {
      // One past the oldest timestamp, so rows sharing its millisecond are not skipped; only
      // those can repeat.
      const page = await fetchMessagePage(ref, { before: oldest.timestamp_ms + 1 });
      if (!page || page === 'missing' || !alive || gen !== generation) return;
      startChangesClock(page);
      let next = freshRows(page.messages, edgeIds(rows, 'start')).concat(rows);
      let after = moreAfter;
      if (next.length > MESSAGE_WINDOW) {
        next = next.slice(0, MESSAGE_WINDOW);
        after = true;
      }
      commit(next, page.has_more_before, after);
    } catch (e: unknown) {
      if (alive) showToast(`Could not load older messages: ${errorText(e)}`, 'error');
    } finally {
      olderInFlight = false;
      if (alive) setOlderLoading(false);
    }
  }

  /**
   * Pages forward from the newest loaded row. `slack` lets rows polled in at the live end grow
   * the window a page past the cap before the oldest drop, so a reader scrolled up a little does
   * not lose rows on every new message.
   */
  async function appendNewer(limit: number, slack: number) {
    const newest = rows[rows.length - 1];
    if (!newest) return;
    const gen = generation;
    const page = await fetchMessagePage(ref, { after: newest.timestamp_ms - 1, limit });
    if (!page || page === 'missing' || !alive || gen !== generation) return;
    startChangesClock(page);
    const fresh = freshRows(page.messages, edgeIds(rows, 'end'));
    if (fresh.length === 0 && page.has_more_after === moreAfter) return;
    let next = rows.concat(fresh);
    let before = moreBefore;
    if (next.length > MESSAGE_WINDOW + slack) {
      next = next.slice(next.length - MESSAGE_WINDOW);
      before = true;
    }
    commit(next, before, page.has_more_after);
  }

  async function loadNewer() {
    if (!moreAfter || newerInFlight || rows.length === 0) return;
    newerInFlight = true;
    setNewerLoading(true);
    try {
      await appendNewer(MESSAGE_PAGE, 0);
    } catch (e: unknown) {
      if (alive) showToast(`Could not load newer messages: ${errorText(e)}`, 'error');
    } finally {
      newerInFlight = false;
      if (alive) setNewerLoading(false);
    }
  }

  /** Away from the live end: counts the messages stored since the window left it. */
  async function countNewSinceLeft() {
    const gen = generation;
    if (liveNewestMs === null) {
      // Opened away from the live end: the newest stored message is where counting starts.
      const page = await fetchMessagePage(ref, { limit: 1 });
      if (!page || page === 'missing' || !alive || gen !== generation) return;
      liveNewestMs = page.messages[0]?.timestamp_ms ?? 0;
      return;
    }
    const page = await fetchMessagePage(ref, { after: liveNewestMs, limit: 100 });
    if (!page || page === 'missing' || !alive || gen !== generation || !moreAfter) return;
    let added = 0;
    for (const m of page.messages) {
      if (m.kind !== 'reaction') added++;
      liveNewestMs = Math.max(liveNewestMs, m.timestamp_ms);
    }
    if (added > 0) setNewSinceLeft((n) => n + added);
  }

  async function pollMessages() {
    try {
      if (rows.length === 0) {
        // An empty chat: its first stored message starts the window at the live end.
        if (jumpLoading()) return;
        const gen = generation;
        const page = await fetchMessagePage(ref, {});
        if (!page || page === 'missing' || !alive || gen !== generation) return;
        if (page.messages.length === 0) return;
        replace(page);
        target({ kind: 'bottom' });
      } else if (moreAfter) {
        await countNewSinceLeft();
      } else if (!newerInFlight) {
        newerInFlight = true;
        try {
          await appendNewer(200, MESSAGE_WINDOW_SLACK);
        } finally {
          newerInFlight = false;
        }
      }
    } catch (e: unknown) {
      console.error('Error polling chat messages', e);
    }
  }

  async function showSent() {
    if (moreAfter || rows.length === 0) await loadLatest();
    else await pollMessages();
  }

  async function jumpToMessage(id: string, query?: string) {
    const held = rows.find((m) => m.message_id === id);
    if (held) {
      target({ kind: 'message', id: held.id, query });
      return;
    }
    const jump = startJump();
    try {
      const page = await fetchMessagePage(ref, { around: id });
      if (!alive || jump.gen !== generation) return;
      const anchor =
        page && page !== 'missing'
          ? (page.messages.find((m) => m.message_id === id)?.id ?? page.anchor_id)
          : undefined;
      if (!page || page === 'missing' || anchor === undefined) {
        showToast(
          page ? 'That message is not stored here' : 'Could not load that message',
          page ? 'info' : 'error'
        );
        // A pane opened on the message still needs something to show.
        if (rows.length === 0) await loadLatest();
        return;
      }
      replace(page);
      target({ kind: 'message', id: anchor, query });
    } catch (e: unknown) {
      if (!alive) return;
      showToast(`Could not load that message: ${errorText(e)}`, 'error');
      if (rows.length === 0) await loadLatest();
    } finally {
      if (alive) setMessagesLoaded(true);
      endJump(jump.id);
    }
  }

  async function jumpToDate(dayStartMs: number) {
    const jump = startJump();
    try {
      const page = await fetchMessagePage(ref, { aroundMs: dayStartMs });
      if (!alive || jump.gen !== generation) return;
      if (!page || page === 'missing') {
        showToast('Could not load messages from that date', 'error');
        return;
      }
      replace(page);
      const shown = rows.filter((m) => m.kind !== 'reaction');
      const first = shown.find((m) => m.timestamp_ms >= dayStartMs) ?? shown[shown.length - 1];
      if (!first) return;
      if (first.timestamp_ms < dayStartMs) {
        showToast('No messages from that date on; showing the latest', 'info');
      }
      target({ kind: 'date', id: first.id });
    } catch (e: unknown) {
      if (alive) showToast(`Could not load messages from that date: ${errorText(e)}`, 'error');
    } finally {
      endJump(jump.id);
    }
  }

  /** While a history sync is pending: checks whether the phone answered and shows what it sent. */
  async function pollHistorySync() {
    const sync = historySync();
    if (sync.status !== 'waiting') return;
    try {
      const page = await fetchMessagePage(ref, { before: sync.anchorMs, limit: 1 });
      if (!page || page === 'missing' || !alive || historySync() !== sync) return;
      const answer = page.history_sync;
      if (answer?.answered_at_ms == null) {
        if (Date.now() - sync.since > HISTORY_SYNC_TIMEOUT_MS)
          setHistorySync({ status: 'timeout' });
        return;
      }
      if (answer.received === 0) {
        setHistorySync({ status: 'empty', reason: answer.status });
        return;
      }
      // The chat pane loads the delivered page when it sees `delivered`, keeping its place. A
      // window moved away from the top already knows older rows exist.
      if (!moreBefore && page.messages.length > 0) {
        moreBefore = true;
        setHasMoreBefore(true);
      }
      setHistorySync({ status: 'delivered', received: answer.received });
    } catch (e: unknown) {
      console.error('Error polling history sync', e);
    }
  }

  async function requestHistorySync() {
    setHistorySync({ status: 'requesting' });
    try {
      const res = await fetch(`${chatApi(ref)}/history/sync`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ count: MESSAGE_PAGE })
      });
      const data = await readJsonBody<{
        anchor_timestamp_ms: number;
        error: string;
        code: string;
      }>(res);
      if (!alive) return;
      if (res.ok) {
        setHistorySync({
          status: 'waiting',
          anchorMs: data.anchor_timestamp_ms ?? rows[0]?.timestamp_ms ?? Date.now(),
          since: Date.now()
        });
      } else if (data.code === 'no_anchor') {
        setHistorySync({ status: 'no_anchor' });
      } else if (data.code === 'offline') {
        setHistorySync({ status: 'offline' });
      } else {
        setHistorySync({ status: 'error', message: data.error || `HTTP ${res.status}` });
      }
    } catch (e: unknown) {
      if (alive) setHistorySync({ status: 'error', message: errorText(e) });
    }
  }

  /** Flips on each tick of a window with nothing waiting for ticks or an HD file. */
  let quietTick = false;

  /**
   * Applies what changed since the last poll. Status and receipts of own messages and the HD
   * file of photos and videos patch the overlay; changes of rows newer than the window are kept
   * for when those rows arrive: a message sent from here is acked, delivered and read within
   * seconds, often before the poll that adds it, and a photo's HD file follows it by seconds.
   * Deletes and edits replace the loaded row's content, and rows deleted for me leave the
   * window; rows newer than the window load with their content as it is then.
   */
  async function pollReadChanges() {
    if (changesSeenMs === null || rows.length === 0) return;
    // Ticks and HD files follow within seconds, so a window waiting for them polls every tick.
    // Deletes and edits can reach any chat at any time: other windows poll every other tick.
    const waiting = (m: ChatMessage) =>
      m.from_me || ((m.kind === 'image' || m.kind === 'video') && !m.hd);
    if (!rows.some(waiting)) {
      quietTick = !quietTick;
      if (quietTick) return;
    }
    try {
      const since = changesSeenMs - READ_CHANGES_OVERLAP_MS;
      const res = await fetch(`${chatApi(ref)}/messages?changed_since=${since}`);
      if (!res.ok) return;
      const data = await readJsonBody<{
        messages: ChatMessage[];
        removed: number[];
        now_ms: number;
      }>(res);
      if (!alive || typeof data.now_ms !== 'number') return;
      changesSeenMs = data.now_ms;
      if (Array.isArray(data.removed) && data.removed.length > 0) dropRows(data.removed);
      const changed = data.messages || [];
      if (changed.length === 0) return;
      const held = new Map(rows.map((m) => [m.id, m]));
      const newestId = rows[rows.length - 1]?.id ?? 0;
      const prev = readChanges();
      let next: Map<number, ReadState> | null = null;
      let content: Map<number, ChatMessage> | null = null;
      for (const m of changed) {
        const row = held.get(m.id);
        if (!row && m.id <= newestId) continue;
        if (row && laterContent(row, m)) {
          content ??= new Map();
          content.set(m.id, withTicks(m, row));
        }
        const known = prev.get(m.id) ?? row;
        const state = known ? furtherReadState(known, m) : m;
        if (known && state === known) continue;
        next ??= new Map(prev);
        next.set(m.id, {
          status: state.status ?? null,
          receipts: state.receipts ?? null,
          hd: state.hd ?? false
        });
      }
      if (next) setReadChanges(next);
      if (content) {
        const replaced = content;
        commit(
          rows.map((r) => replaced.get(r.id) ?? r),
          moreBefore,
          moreAfter
        );
        const ed = editing();
        if (ed && replaced.get(ed.id)?.deleted) setEditing(null);
      }
    } catch (e: unknown) {
      console.error('Error polling message changes', e);
    }
  }

  async function tick() {
    // Rows first, so changes polled next find the rows they name.
    await Promise.all([pollMessages(), pollHistorySync()]);
    await pollReadChanges();
    // The account connected or dropped since the details loaded: its send state changed.
    const loaded = detail();
    if (!alive || !loaded) return;
    const account = accounts().find((a) => a.account_id === ref.accountId);
    const connected = !!account && getAccountStatusState(account.status) === 'Connected';
    if (connected !== loaded.connected) await fetchDetail();
  }

  // One-shot first load when the session opens; these are plain calls, not tracked reads.
  /* eslint-disable solid/reactivity -- first load runs once per session */
  fetchDetail();
  const listed = chatListEntry(ref);
  if (messageId) jumpToMessage(messageId);
  else if (listed && (listed.unread_count ?? 0) > 0) loadAtUnread(listed);
  else loadLatest();
  /* eslint-enable solid/reactivity */

  return {
    ref,
    detail,
    detailLoading,
    detailError,
    messages,
    hasMoreBefore,
    hasMoreAfter,
    messagesLoaded,
    olderLoading,
    newerLoading,
    jumpLoading,
    newSinceLeft,
    scrollTarget,
    historySync,
    readState,
    fetchDetail,
    loadOlder,
    loadNewer,
    loadLatest,
    jumpToMessage,
    jumpToDate,
    pollMessages,
    showSent,
    requestHistorySync,
    tick,
    editing,
    startEdit: (m) => setEditing(m),
    cancelEdit: () => setEditing(null),
    editMessage,
    deleteMessage,
    close: () => {
      alive = false;
    }
  };
}

/** One pane of the Chats page. `id` stays while the pane moves on to other chats. */
export interface ChatPane {
  id: number;
  session: ChatSession;
}

export const MAX_CHAT_PANES = 3;
const PANES_KEY = 'wasche_chat_panes';
const PINS_KEY = 'wasche_chat_pins';

// Signals only reflect a write after the next flush; these plain copies answer synchronous reads.
let panesNow: ChatPane[] = [];
let focusedNow: number | null = null;
let listShownNow = false;
let tabNow: ChatKind =
  typeof window !== 'undefined' && window.location.pathname.startsWith('/chats')
    ? chatsLocationFromUrl().kind
    : 'group';
let nextPaneId = 1;
/** How many panes fit side by side in the content area; the page sets it as it resizes. */
let paneRoom = 1;
/** Panes restored from this browser tab's last visit, dropped if the lists lack their chat. */
let unverifiedSessions = new Set<ChatSession>();

const [chatPanes, setChatPanes] = createSignal<ChatPane[]>([]);
const [focusedPaneId, setFocusedPaneId] = createSignal<number | null>(null);
const [chatTab, setChatTab] = createSignal<ChatKind>(tabNow);
const [chatListShown, setChatListShown] = createSignal(false);
/** Open panes, left to right. */
export { chatPanes };
/** The pane that list clicks open chats in. */
export { focusedPaneId };
/** The shown list: Groups or Personal. */
export { chatTab };
/** At 900 px and below, the list shows instead of the focused pane. */
export { chatListShown };
export const focusedChat = (): ChatRef | null =>
  chatPanes().find((p) => p.id === focusedPaneId())?.session.ref ?? null;

/** Publishes the panes and keeps them for a reload of this browser tab. */
function commitPanes(panes: ChatPane[], focused: number | null) {
  panesNow = panes;
  focusedNow = focused;
  setChatPanes(panes);
  setFocusedPaneId(focused);
  try {
    sessionStorage.setItem(
      PANES_KEY,
      JSON.stringify({
        chats: panes.map((p) => ({ accountId: p.session.ref.accountId, jid: p.session.ref.jid })),
        focused: Math.max(
          0,
          panes.findIndex((p) => p.id === focused)
        )
      })
    );
  } catch {}
}

function setListShown(shown: boolean) {
  listShownNow = shown;
  setChatListShown(shown);
}

const newPane = (ref: ChatRef, messageId?: string): ChatPane => ({
  id: nextPaneId++,
  session: createChatSession(ref, messageId)
});
const paneOf = (ref: ChatRef) => panesNow.find((p) => sameChat(p.session.ref, ref));

if (typeof window !== 'undefined') {
  try {
    const saved = JSON.parse(sessionStorage.getItem(PANES_KEY) || 'null');
    const refs: ChatRef[] = [];
    for (const r of Array.isArray(saved?.chats) ? saved.chats : []) {
      if (isChatRef(r) && !refs.some((x) => sameChat(x, r))) refs.push(r);
    }
    // eslint-disable-next-line solid/reactivity -- restoring saved panes once at startup
    const panes = refs.slice(0, MAX_CHAT_PANES).map((r) => newPane(r));
    unverifiedSessions = new Set(panes.map((p) => p.session));
    const focused = Number.isInteger(saved?.focused) ? panes[saved.focused] : undefined;
    commitPanes(panes, (focused ?? panes[0])?.id ?? null);
  } catch {}
}

/** The page reports how many panes of the minimum width its content area holds. */
export function setChatPaneRoom(room: number) {
  paneRoom = Math.max(1, room);
}

/** Another pane can open beside the others: under the cap, and the content area has room. */
export const canSplitChats = () => panesNow.length < MAX_CHAT_PANES && panesNow.length < paneRoom;

/** The Chats page URL: the shown list and the focused pane's chat (none while the list shows). */
export function currentChatsPath() {
  const params = new URLSearchParams({ kind: tabNow });
  const pane = listShownNow ? undefined : panesNow.find((p) => p.id === focusedNow);
  if (pane) {
    params.set('account', pane.session.ref.accountId);
    params.set('jid', pane.session.ref.jid);
  }
  return `/chats?${params}`;
}

/**
 * Adds a history entry for the page. `fromList` marks a chat opened while the list showed in its
 * place (phones, or no chat open yet): Back to list then steps back to that entry.
 */
function pushChatsUrl(fromList: boolean) {
  if (typeof window === 'undefined') return;
  const path = currentChatsPath();
  if (window.location.pathname + window.location.search !== path) {
    window.history.pushState({ view: 'chats', fromList }, '', path);
  }
}

/** Keeps the URL on the focused chat without a history entry (focus moves, panes close). */
function replaceChatsUrl() {
  if (typeof window === 'undefined' || view() !== 'chats') return;
  const path = currentChatsPath();
  if (window.location.pathname + window.location.search !== path) {
    window.history.replaceState({ ...window.history.state, view: 'chats' }, '', path);
  }
}

/** Where `openChat` puts a chat. */
export interface ChatPlacement {
  /** The pane to show it in or beside; the focused pane when absent. */
  paneId?: number;
  /** `replace` shows it in that pane; `left` and `right` open a new pane on that side. */
  side?: 'replace' | 'left' | 'right';
  /** A stored message to show (a search hit) instead of the newest messages. */
  messageId?: string;
}

/**
 * Opens a chat and focuses its pane. A chat already open in a pane only focuses that pane (and
 * jumps to `messageId`). A new pane needs room: with three open it does nothing but say so, and
 * where the content area is too narrow for another pane the chat replaces the target pane's
 * instead.
 */
export function openChat(ref: ChatRef, place: ChatPlacement = {}, pushHistory = true) {
  const open = paneOf(ref);
  const anchor = panesNow.find((p) => p.id === (place.paneId ?? focusedNow)) ?? panesNow[0];
  let side = place.side ?? 'replace';
  if (!open && anchor && side !== 'replace') {
    if (panesNow.length >= MAX_CHAT_PANES) {
      showToast('Close a pane to open another chat', 'info');
      return;
    }
    if (!canSplitChats()) side = 'replace';
  }
  let panes = panesNow;
  let focus: number;
  if (open) {
    focus = open.id;
    if (place.messageId) open.session.jumpToMessage(place.messageId);
  } else if (!anchor) {
    const pane = newPane(ref, place.messageId);
    panes = [pane];
    focus = pane.id;
  } else if (side === 'replace') {
    anchor.session.close();
    const pane = { id: anchor.id, session: createChatSession(ref, place.messageId) };
    panes = panes.map((p) => (p === anchor ? pane : p));
    focus = pane.id;
  } else {
    const pane = newPane(ref, place.messageId);
    const at = panes.indexOf(anchor) + (side === 'right' ? 1 : 0);
    panes = [...panes.slice(0, at), pane, ...panes.slice(at)];
    focus = pane.id;
  }
  // Read before the list hides: an entry left from the list view is one Back can return to.
  const fromList = listShownNow || panesNow.length === 0;
  setListShown(false);
  commitPanes(panes, focus);
  if (pushHistory) pushChatsUrl(fromList);
}

/** Makes a pane the one list clicks open chats in. */
export function focusChatPane(id: number) {
  if (id === focusedNow || !panesNow.some((p) => p.id === id)) return;
  commitPanes(panesNow, id);
  replaceChatsUrl();
}

/** Closes a pane; closing the focused one focuses its left neighbour (else the next). */
export function closeChatPane(id: number) {
  const at = panesNow.findIndex((p) => p.id === id);
  if (at < 0) return;
  panesNow[at].session.close();
  const panes = panesNow.filter((p) => p.id !== id);
  const focus = focusedNow === id ? (panes[Math.max(0, at - 1)]?.id ?? null) : focusedNow;
  commitPanes(panes, focus);
  replaceChatsUrl();
}

/** Moves a pane to index `to` of the row, keeping every pane's chat and the focus. */
export function moveChatPane(id: number, to: number) {
  const from = panesNow.findIndex((p) => p.id === id);
  const at = Math.max(0, Math.min(to, panesNow.length - 1));
  if (from < 0 || from === at) return;
  const panes = panesNow.filter((p) => p.id !== id);
  panes.splice(at, 0, panesNow[from]);
  commitPanes(panes, focusedNow);
}

/** At 900 px and below: shows the list in place of the open chat (its Back button). */
export function showChatList() {
  setListShown(true);
  pushChatsUrl(false);
}

/** Switches between the Groups and Personal lists; the open panes stay. */
export function switchChatTab(kind: ChatKind) {
  if (kind === tabNow) return;
  tabNow = kind;
  setChatTab(kind);
  pushChatsUrl(false);
}

/** Applies a URL (page load, Back and Forward): the shown list, and focuses or opens its chat. */
export function showChatsLocation(loc: ChatsLocation) {
  tabNow = loc.kind;
  setChatTab(loc.kind);
  if (loc.chat) openChat(loc.chat, {}, false);
  else setListShown(true);
}

/** Drops restored panes whose chat the loaded lists no longer have. */
function dropUnlistedPanes(chats: Chat[]) {
  if (unverifiedSessions.size === 0) return;
  const listed = new Set(chats.map((c) => chatKey({ accountId: c.account_id, jid: c.jid })));
  const gone = panesNow.filter(
    (p) => unverifiedSessions.has(p.session) && !listed.has(chatKey(p.session.ref))
  );
  unverifiedSessions = new Set();
  if (gone.length === 0) return;
  for (const p of gone) p.session.close();
  const panes = panesNow.filter((p) => !gone.includes(p));
  commitPanes(panes, panes.some((p) => p.id === focusedNow) ? focusedNow : (panes[0]?.id ?? null));
  replaceChatsUrl();
}

// ── Pinned chats: kept in this browser, in pin order ──

function readPins(): ChatRef[] {
  if (typeof window === 'undefined') return [];
  try {
    const raw = JSON.parse(localStorage.getItem(PINS_KEY) || '[]');
    const pins: ChatRef[] = [];
    for (const r of Array.isArray(raw) ? raw : []) {
      if (isChatRef(r) && !pins.some((p) => sameChat(p, r))) {
        pins.push({ accountId: r.accountId, jid: r.jid });
      }
    }
    return pins;
  } catch {
    return [];
  }
}

let pinsNow = readPins();
const [chatPins, setChatPins] = createSignal<ChatRef[]>(pinsNow);
/** Pinned chats in pin order, listed or not. */
export { chatPins };
export const isChatPinned = (ref: ChatRef) => chatPins().some((p) => sameChat(p, ref));

export function toggleChatPin(ref: ChatRef) {
  pinsNow = pinsNow.some((p) => sameChat(p, ref))
    ? pinsNow.filter((p) => !sameChat(p, ref))
    : [...pinsNow, { accountId: ref.accountId, jid: ref.jid }];
  setChatPins(pinsNow);
  try {
    localStorage.setItem(PINS_KEY, JSON.stringify(pinsNow));
  } catch {}
}

/**
 * Loads the group and personal chat lists in one request. `refresh` first asks WhatsApp for the
 * group lists of the connected numbers.
 */
export async function fetchChats(refresh = false) {
  if (refresh) setChatsRefreshing(true);
  const startedAt = performance.now();
  try {
    const res = await fetch(`/api/chats${refresh ? '?refresh=1' : ''}`);
    const data = await readJsonBody<{
      chats: Chat[];
      refresh_errors: { account_id: string; error: string }[];
      error: string;
    }>(res);
    if (!res.ok) {
      if (refresh)
        showToast(`Could not refresh group chats: ${data.error || `HTTP ${res.status}`}`, 'error');
      return;
    }
    const groups: GroupChat[] = [];
    const personal: PersonalChat[] = [];
    for (const c of data.chats || []) {
      const override =
        readOverrides.size > 0
          ? readOverrides.get(chatKey({ accountId: c.account_id, jid: c.jid }))
          : undefined;
      const chat = override ? { ...c, ...override.patch } : c;
      if (chat.kind === 'group') groups.push(chat);
      else if (chat.kind === 'personal') personal.push(chat);
    }
    // A list asked for after a mark settled already carries it.
    for (const [key, o] of readOverrides) {
      if (o.settledAt !== null && o.settledAt < startedAt) readOverrides.delete(key);
    }
    if (JSON.stringify(groups) !== JSON.stringify(groupChats())) setGroupChats(groups);
    if (JSON.stringify(personal) !== JSON.stringify(personalChats())) setPersonalChats(personal);
    dropUnlistedPanes(data.chats || []);
    for (const err of data.refresh_errors || []) {
      showToast(`Could not refresh ${err.account_id}: ${err.error}`, 'error');
    }
  } catch (e: unknown) {
    if (refresh) showToast(`Could not refresh group chats: ${errorText(e)}`, 'error');
    else console.error('Error fetching chats', e);
  } finally {
    setChatsLoaded(true);
    if (refresh) setChatsRefreshing(false);
  }
}

type ReadPatch = Pick<Chat, 'unread_count' | 'marked_unread' | 'read_upto_ms'>;

/**
 * Marks applied to the lists before the daemon confirmed them. A list request that started
 * before a mark settled may still carry the old state, so the mark is laid over it until a
 * request started after it lands.
 */
const readOverrides = new Map<string, { patch: ReadPatch; settledAt: number | null }>();
const [readMarksBusy, setReadMarksBusy] = createSignal<ReadonlySet<string>>(new Set());
/** A Mark as read or Mark as unread of this chat is in flight. */
export const chatReadBusy = (ref: ChatRef) => readMarksBusy().has(chatKey(ref));

function patchListedChat(ref: ChatRef, patch: ReadPatch) {
  const patched = <T extends Chat>(list: T[]): T[] =>
    list.map((c) => (c.account_id === ref.accountId && c.jid === ref.jid ? { ...c, ...patch } : c));
  if (chatKindOf(ref.jid) === 'group') setGroupChats(patched(groupChats()));
  else setPersonalChats(patched(personalChats()));
}

/**
 * Marks a chat read (sends read receipts for its unread messages: senders see blue ticks, and
 * the phone shows it read) or unread (only the phone and this list change). The list updates at
 * once and goes back if the daemon refuses.
 */
async function postReadMark(ref: ChatRef, read: boolean) {
  const key = chatKey(ref);
  if (readMarksBusy().has(key)) return;
  const before = chatListEntry(ref);
  const previous: ReadPatch = {
    unread_count: before?.unread_count,
    marked_unread: before?.marked_unread,
    read_upto_ms: before?.read_upto_ms
  };
  const override: { patch: ReadPatch; settledAt: number | null } = {
    patch: read
      ? {
          unread_count: 0,
          marked_unread: false,
          read_upto_ms: before?.last_message_at ?? before?.read_upto_ms ?? null
        }
      : { marked_unread: true },
    settledAt: null
  };
  readOverrides.set(key, override);
  setReadMarksBusy((prev) => new Set(prev).add(key));
  patchListedChat(ref, override.patch);
  try {
    const res = await fetch(`${chatApi(ref)}/${read ? 'read' : 'unread'}`, { method: 'POST' });
    const data = await readJsonBody<{
      unread_count: number;
      marked_unread: boolean;
      error: string;
    }>(res);
    if (!res.ok) throw new Error(data.error || `HTTP ${res.status}`);
    override.patch = {
      ...override.patch,
      unread_count: data.unread_count ?? override.patch.unread_count,
      marked_unread: data.marked_unread ?? override.patch.marked_unread
    };
    patchListedChat(ref, override.patch);
  } catch (e: unknown) {
    readOverrides.delete(key);
    patchListedChat(ref, previous);
    showToast(`Could not mark as ${read ? 'read' : 'unread'}: ${errorText(e)}`, 'error');
  } finally {
    override.settledAt = performance.now();
    setReadMarksBusy((prev) => {
      const next = new Set(prev);
      next.delete(key);
      return next;
    });
  }
}

export const markChatRead = (ref: ChatRef) => postReadMark(ref, true);
export const markChatUnread = (ref: ChatRef) => postReadMark(ref, false);

/** Who got, read and played one of your messages. Throws with the daemon's error. */
export async function fetchMessageReceipts(
  ref: ChatRef,
  messageId: string
): Promise<MessageReceiptInfo> {
  const res = await fetch(`${chatApi(ref)}/messages/${encodeURIComponent(messageId)}/receipts`);
  const data = await readJsonBody<MessageReceiptInfo & { error: string }>(res);
  if (!res.ok) throw new Error(data.error || `HTTP ${res.status}`);
  return {
    message_id: data.message_id ?? messageId,
    total: data.total ?? null,
    members: data.members || []
  };
}

/**
 * Personal chats are built from stored messages; their names come from the contacts store.
 * Refreshing asks every connected number to resync its contact names from WhatsApp, which
 * lands in the background, then reloads the lists.
 */
export async function refreshPersonalChats() {
  setChatsRefreshing(true);
  try {
    const res = await fetch('/api/contacts/sync', { method: 'POST' });
    const data = await readJsonBody<{ success?: boolean; error?: string }>(res);
    if (!res.ok || !data.success) {
      showToast(
        `Could not update names from your phone contacts: ${data.error || `HTTP ${res.status}`}`,
        'error'
      );
      return;
    }
    await new Promise((resolve) => setTimeout(resolve, 1500));
    await fetchChats();
  } catch (e: unknown) {
    showToast(`Could not update names from your phone contacts: ${errorText(e)}`, 'error');
  } finally {
    setChatsRefreshing(false);
  }
}

/** Sends to the chat from its linked number; true when WhatsApp accepted it. */
export async function sendChatMessage(
  ref: ChatRef,
  message: string,
  attachments: SendAttachment[]
): Promise<boolean> {
  try {
    const { res, data } = await postMessageSend(ref.jid, ref.accountId, message, attachments);
    if (res.ok && data.success !== false) {
      await paneOf(ref)?.session.showSent();
      return true;
    }
    const reason: ChatSendBlockReason | undefined =
      data.code === 'offline'
        ? 'offline'
        : data.code === 'group_send_blocked'
          ? data.reason
          : undefined;
    if (reason) {
      showToast(sendBlockMessage(reason, ref.accountId), 'error');
      // The block reason changed since the details were loaded.
      paneOf(ref)?.session.fetchDetail();
    } else {
      showToast(`Could not send the message: ${data.error || `HTTP ${res.status}`}`, 'error');
    }
  } catch (e: unknown) {
    showToast(`Could not send the message: ${errorText(e)}`, 'error');
  }
  return false;
}

/** Search results per request; "Load more" asks for the next page by offset. */
const CHAT_SEARCH_PAGE = 30;

/**
 * Stored messages matching `q`, best match first or newest first (`sort`), of one chat kind
 * or one chat. Throws with the daemon's error, or an `AbortError` when `signal` cancels a stale
 * request.
 */
export async function searchChatMessages(
  query: { q: string; offset: number; kind?: ChatKind; chat?: ChatRef; sort?: ChatSearchSort },
  signal: AbortSignal
): Promise<{ hits: ChatSearchHit[]; hasMore: boolean }> {
  const params = new URLSearchParams({
    q: query.q,
    limit: String(CHAT_SEARCH_PAGE),
    offset: String(query.offset)
  });
  if (query.kind) params.set('kind', query.kind);
  if (query.chat) {
    params.set('account_id', query.chat.accountId);
    params.set('jid', query.chat.jid);
  }
  if (query.sort) params.set('sort', query.sort);
  const res = await fetch(`/api/chats/search?${params}`, { signal });
  const data = await readJsonBody<{ hits: ChatSearchHit[]; has_more: boolean; error: string }>(res);
  if (!res.ok) throw new Error(data.error || `HTTP ${res.status}`);
  return { hits: data.hits || [], hasMore: !!data.has_more };
}

/** The Chats page's share of the poll: both lists, then every open pane. */
async function pollChats() {
  await Promise.all([fetchChats(), ...panesNow.map((p) => p.session.tick())]);
}

/** Opens the Contacts page on every account, searching for `query` within `groupId` (or all). */
export function openContacts(query: string, groupId: number | null = null) {
  setContactsSearchQuery(query);
  setSelectedAccountForContacts('all');
  setSelectedGroupForContacts(groupId);
  switchView('contacts');
}
