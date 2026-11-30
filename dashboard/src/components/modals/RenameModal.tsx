import { createSignal } from 'solid-js';
import { renameCampaign, renameAccount, updateContactName } from '../store';

export default function RenameModal(props: {
  type: 'rename_campaign' | 'rename_account' | 'edit_contact';
  targetId: number | string;
  initialName: string;
  onClose: () => void;
}) {
  const [renameInput, setRenameInput] = createSignal(props.initialName);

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
        <label for="rename-input" class="block text-xs font-medium text-[#8696a0] mb-1.5">
          {props.type === 'edit_contact' ? 'Contact display name' : 'New name'}
        </label>
        <input
          id="rename-input"
          type="text"
          class="w-full bg-[#111b21] border border-[#2a3942] rounded-xl px-3.5 py-2.5 text-sm text-[#e9edef] focus:outline-none focus:border-[#00a884]"
          value={renameInput()}
          onInput={(e) => setRenameInput(e.currentTarget.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter') handleSave();
          }}
        />
      </div>
      <div class="modal-footer justify-end!">
        <button
          type="button"
          class="btn-cancel h-8 px-3.5 text-xs font-medium rounded-lg cursor-pointer"
          onClick={props.onClose}
        >
          Cancel
        </button>
        <button
          type="button"
          class="btn-accent h-8 px-3.5 text-xs font-medium rounded-lg cursor-pointer"
          disabled={!renameInput().trim()}
          onClick={handleSave}
        >
          Save Changes
        </button>
      </div>
    </div>
  );
}
