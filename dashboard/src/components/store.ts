import { createSignal } from 'solid-js';
import { phoneText } from './MaskedPhone';
import type {
  Account,
  Campaign,
  CampaignDetails,
  Contact,
  ContactGroup,
  ImportInvalidRow,
  ToastItem,
  ActiveModal,
  AttachmentInfo
} from './types';

const getInitialView = (): 'campaigns' | 'campaign-detail' | 'devices' | 'contacts' => {
  if (typeof window === 'undefined') return 'campaigns';
  const path = window.location.pathname;
  if (path.startsWith('/devices')) return 'devices';
  if (path.startsWith('/contacts')) return 'contacts';
  const urlId = new URLSearchParams(window.location.search).get('id');
  if (urlId) return 'campaign-detail';
  return 'campaigns';
};
const getInitialCampId = (): number | null => {
  if (typeof window === 'undefined') return null;
  const urlId = new URLSearchParams(window.location.search).get('id');
  return urlId ? parseInt(urlId) : null;
};
export const [view, setView] = createSignal<
  'campaigns' | 'campaign-detail' | 'devices' | 'contacts'
>(getInitialView());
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
  resend_aborted: 'Resending aborted recipients'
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
export function switchView(
  newView: 'campaigns' | 'campaign-detail' | 'devices' | 'contacts',
  campaignId: number | null = null,
  pushHistory = true
) {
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
  }
}

export async function controlCampaign(
  id: number,
  action: 'pause' | 'resume' | 'abort' | 'rerun' | 'retry_failed' | 'delete' | 'resend_aborted'
) {
  try {
    if (
      action === 'rerun' ||
      action === 'retry_failed' ||
      action === 'resume' ||
      action === 'resend_aborted'
    ) {
      lastAutoOpenedRunningRunId = null;
      setSelectedRunId(null);
      setDetailTab('runs');
    }
    if (
      action === 'rerun' ||
      action === 'retry_failed' ||
      action === 'resume' ||
      action === 'resend_aborted'
    ) {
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
      showToast(data.error || `Could not  the campaign`, 'error');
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
      showToast(`Added ${plural(recipients.length, 'recipient')}`, 'success');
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
      setActiveModal(null);
    } else {
      showToast(data.error || 'Could not rename account', 'error');
    }
  } catch (e: unknown) {
    const msg = e instanceof Error ? e.message : String(e);
    showToast(`Could not rename the account: ${msg}`, 'error');
  }
}

export async function sendDirectMessage(
  jid: string,
  accountId: string,
  message: string,
  attachments?: Array<{
    file_name: string;
    file_data: string;
    mime_type: string;
    send_as: 'media' | 'document';
    thumbnail_data?: string;
  }> | null
) {
  try {
    const res = await fetch('/api/messages/send', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        recipient: jid,
        jid,
        account_id: accountId,
        message,
        attachments: attachments || [],
        attachment: attachments?.[0] || null
      })
    });
    // Error bodies are not always JSON (proxies, crashes); fall back to the HTTP status.
    const text = await res.text();
    let data: { success?: boolean; error?: string } = {};
    try {
      data = JSON.parse(text);
    } catch {}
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
