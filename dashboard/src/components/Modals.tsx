import { Show, Loading, lazy } from 'solid-js';
import { Dialog } from '@kobalte/core/dialog';
import { activeModal, setActiveModal } from './store';
import { X } from '../icons';

import AddAccountModal from './modals/AddAccountModal';
import QrScanModal from './modals/QrScanModal';
import PairPhoneModal from './modals/PairPhoneModal';
import DirectMessageModal from './modals/DirectMessageModal';
import AddContactsModal from './modals/AddContactsModal';
import CreateCampaignModal from './modals/CreateCampaignModal';
import RenameModal from './modals/RenameModal';
import DuplicateCampaignModal from './modals/DuplicateCampaignModal';
import ConfirmModal from './modals/ConfirmModal';
import VideoTrimmerModal from './modals/VideoTrimmerModal';
import PhotoStudioModal from './modals/PhotoStudioModal';

// The importers pull in the country picker and its data; load them on first open.
const ImportContactsModal = lazy(() => import('./modals/ImportContactsModal'));
const ImportRecipientsModal = lazy(() => import('./modals/ImportRecipientsModal'));
const importFallback = <p class="text-xs text-text-muted py-6 text-center">Loading importer…</p>;

export default function Modals() {
  const modal = () => activeModal();
  const isOpen = () => modal() !== null;

  const handleClose = () => {
    setActiveModal(null);
  };

  const getModalTitle = () => {
    const m = modal();
    if (!m) return '';
    switch (m.type) {
      case 'add_account':
        return 'Add WhatsApp account';
      case 'qr':
        return `Scan QR code • ${m.accountId}`;
      case 'pair_phone':
        return `Pair by phone number • ${m.accountId}`;
      case 'direct_message':
        return m.name ? `Direct message • ${m.name}` : 'Direct message';
      case 'add_contacts':
        return 'Add recipients';
      case 'import_recipients':
        return 'Import recipients';
      case 'import_contacts':
        return 'Import contacts';
      case 'create_campaign':
        return 'New campaign';
      case 'rename_campaign':
        return 'Rename campaign';
      case 'duplicate_campaign':
        return 'Duplicate campaign';
      case 'rename_account':
        return 'Rename WhatsApp account';
      case 'edit_contact':
        return 'Edit contact name';
      case 'confirm':
        return m.title;
      case 'cut_video':
        return 'Trim video';
      case 'edit_photo':
        return 'Edit photo';
      default:
        return '';
    }
  };

  const getModalDescription = () => {
    switch (modal()?.type) {
      case 'import_contacts':
        return 'Add numbers from a spreadsheet or a pasted list to your contacts, optionally into a group.';
      case 'import_recipients':
        return 'Queue spreadsheet rows as campaign recipients. Extra columns become template variables.';
      default:
        return '';
    }
  };

  const getMaxWidthClass = () => {
    const m = modal();
    if (!m) return 'max-w-sm';
    switch (m.type) {
      case 'direct_message':
      case 'create_campaign':
        return 'max-w-xl';
      case 'add_contacts':
        return 'max-w-3xl';
      case 'import_contacts':
      case 'import_recipients':
        return 'max-w-2xl';
      case 'cut_video':
        return 'max-w-lg';
      case 'edit_photo':
        return 'max-w-2xl';
      case 'confirm':
      case 'duplicate_campaign':
        return 'max-w-md';
      case 'pair_phone':
      case 'add_account':
      case 'rename_campaign':
      case 'rename_account':
        return 'max-w-sm';
      case 'edit_contact':
      default:
        return 'max-w-sm';
    }
  };

  return (
    <Dialog open={isOpen()} onOpenChange={(open) => !open && handleClose()}>
      <Dialog.Portal>
        <Dialog.Overlay class="fixed inset-0 z-50 bg-black/80 animate-fade" />
        <div class="fixed inset-0 z-50 flex items-center justify-center p-4 pointer-events-none">
          <Dialog.Content
            class={[
              'pointer-events-auto bg-card border border-border-light rounded-2xl shadow-modal w-full max-h-[90vh] overflow-hidden flex flex-col animate-modal',
              getMaxWidthClass()
            ]}
            // A modal can mark the field to start in with `data-autofocus`: it opens focused
            // with its text selected. Without one, Kobalte focuses the first focusable.
            onOpenAutoFocus={(e: Event) => {
              const field = document.querySelector<HTMLInputElement>(
                '[role="dialog"] input[data-autofocus]'
              );
              if (!field) return;
              e.preventDefault();
              field.focus();
              field.select();
            }}
          >
            {/* Header */}
            <div class="min-h-14 px-6 py-3 border-b border-border flex items-center justify-between gap-4 shrink-0 bg-panel">
              <div class="min-w-0">
                <Dialog.Title class="text-base font-bold text-text-main m-0 tracking-tight truncate">
                  {getModalTitle()}
                </Dialog.Title>
                <Show when={getModalDescription()}>
                  <Dialog.Description class="text-xs text-text-muted mt-0.5 mb-0">
                    {getModalDescription()}
                  </Dialog.Description>
                </Show>
              </div>
              <button
                type="button"
                aria-label="Close"
                class="focus-ring w-8 h-8 shrink-0 justify-center"
                onClick={handleClose}
              >
                <X size={18} />
              </button>
            </div>

            {/* Body */}
            <div class="modal-body flex-1 min-h-0 p-6 overflow-y-auto space-y-4">
              <Show when={modal()?.type === 'add_account'}>
                <AddAccountModal onClose={handleClose} />
              </Show>

              <Show when={modal()?.type === 'qr'}>
                <QrScanModal
                  accountId={(modal() as any)?.accountId || ''}
                  onClose={handleClose}
                  onSwitchToPhone={() =>
                    setActiveModal({
                      type: 'pair_phone',
                      accountId: (modal() as any)?.accountId || ''
                    })
                  }
                />
              </Show>

              <Show when={modal()?.type === 'pair_phone'}>
                <PairPhoneModal
                  accountId={(modal() as any)?.accountId || ''}
                  onClose={handleClose}
                />
              </Show>

              <Show when={modal()?.type === 'direct_message'}>
                <DirectMessageModal
                  jid={(modal() as any)?.jid}
                  accountId={(modal() as any)?.accountId}
                  name={(modal() as any)?.name}
                  preserveState={(modal() as any)?.preserveState}
                  onClose={handleClose}
                />
              </Show>

              <Show when={modal()?.type === 'add_contacts'}>
                <AddContactsModal
                  campaignId={(modal() as any)?.campaignId || 0}
                  onClose={handleClose}
                />
              </Show>

              <Show when={modal()?.type === 'import_recipients'}>
                <Loading fallback={importFallback}>
                  <ImportRecipientsModal
                    campaignId={(() => {
                      const m = modal();
                      return m?.type === 'import_recipients' ? m.campaignId : 0;
                    })()}
                    onClose={handleClose}
                  />
                </Loading>
              </Show>

              <Show when={modal()?.type === 'import_contacts'}>
                <Loading fallback={importFallback}>
                  <ImportContactsModal onClose={handleClose} />
                </Loading>
              </Show>

              <Show when={modal()?.type === 'create_campaign'}>
                <CreateCampaignModal
                  preserveState={(modal() as any)?.preserveState}
                  onClose={handleClose}
                />
              </Show>

              <Show
                when={
                  modal()?.type === 'rename_campaign' ||
                  modal()?.type === 'rename_account' ||
                  modal()?.type === 'edit_contact'
                }
              >
                <RenameModal
                  type={(modal() as any)?.type}
                  targetId={
                    (modal() as any)?.type === 'rename_campaign'
                      ? (modal() as any)?.campaignId
                      : (modal() as any)?.type === 'rename_account'
                        ? (modal() as any)?.accountId
                        : (modal() as any)?.jid
                  }
                  initialName={(modal() as any)?.currentName || ''}
                  onClose={handleClose}
                />
              </Show>

              <Show
                when={(() => {
                  const m = modal();
                  return m?.type === 'duplicate_campaign' ? m : null;
                })()}
              >
                {(m) => (
                  <DuplicateCampaignModal
                    campaignId={m().campaignId}
                    currentName={m().currentName}
                    targetCount={m().targetCount}
                    onClose={handleClose}
                  />
                )}
              </Show>

              <Show when={modal()?.type === 'confirm'}>
                <ConfirmModal
                  title={(modal() as any)?.title || ''}
                  message={(modal() as any)?.message || ''}
                  confirmLabel={(() => {
                    const m = modal();
                    return m?.type === 'confirm' ? m.confirmLabel : undefined;
                  })()}
                  onConfirm={(modal() as any)?.onConfirm || (() => {})}
                  // What was confirmed can open another modal, which stays.
                  onClose={() => {
                    if (activeModal()?.type === 'confirm') handleClose();
                  }}
                />
              </Show>

              <Show when={modal()?.type === 'cut_video'}>
                <VideoTrimmerModal data={modal() as any} onClose={handleClose} />
              </Show>

              <Show when={modal()?.type === 'edit_photo'}>
                <PhotoStudioModal data={modal() as any} onClose={handleClose} />
              </Show>
            </div>
          </Dialog.Content>
        </div>
      </Dialog.Portal>
    </Dialog>
  );
}
