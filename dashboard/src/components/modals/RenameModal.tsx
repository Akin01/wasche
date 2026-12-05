import { createSignal, untrack } from 'solid-js';
import { renameCampaign, renameAccount, updateContactName } from '../store';

export default function RenameModal(props: {
  type: 'rename_campaign' | 'rename_account' | 'edit_contact';
  targetId: number | string;
  initialName: string;
  onClose: () => void;
}) {
  // Seeded once from the name being renamed; the field is the user's from then on.
  const [renameInput, setRenameInput] = createSignal(untrack(() => props.initialName));

  const handleSave = () => {
    const val = renameInput().trim();
    if (!val) return;
    if (props.type === 'rename_campaign') {
      renameCampaign(props.targetId as number, val);
    } else if (props.type === 'rename_account') {
      renameAccount(props.targetId as string, val);
    } else {
      updateContactName(props.targetId as string, val);
    }
    props.onClose();
  };

  return (
    <div class="space-y-4">
      <div>
        <label for="rename-input" class="block text-xs font-medium text-text-muted mb-1.5">
          {props.type === 'edit_contact' ? 'Contact display name' : 'New name'}
        </label>
        <input
          id="rename-input"
          type="text"
          class="w-full bg-panel border border-border-light rounded-xl px-3.5 py-2.5 text-sm text-text-main focus:outline-none focus:border-accent"
          value={renameInput()}
          onInput={(e) => setRenameInput(e.currentTarget.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter') handleSave();
          }}
        />
      </div>
      <div class="modal-footer justify-end">
        <button
          type="button"
          class="btn-cancel leading-(--text-xs--line-height)"
          onClick={() => props.onClose()}
        >
          Cancel
        </button>
        <button
          type="button"
          class="btn-accent leading-(--text-xs--line-height)"
          disabled={!renameInput().trim()}
          onClick={handleSave}
        >
          Save changes
        </button>
      </div>
    </div>
  );
}
