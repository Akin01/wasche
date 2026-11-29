import { createSignal, onSettled, Show, For } from 'solid-js';
import {
  contactGroups,
  createContactGroup,
  deleteContactGroup,
  fetchContactGroups,
  renameContactGroup
} from '../store';
import { groupColor } from '../groups';
import { TEXT_INPUT_CLASS } from '../import/ImportFields';
import { Check, Pencil, Plus, Trash2, X } from '../../icons';

export default function ManageGroupsModal(props: { onClose: () => void }) {
  const [newName, setNewName] = createSignal('');
  const [creating, setCreating] = createSignal(false);
  const [editingId, setEditingId] = createSignal<number | null>(null);
  const [editingName, setEditingName] = createSignal('');
  const [confirmDeleteId, setConfirmDeleteId] = createSignal<number | null>(null);

  onSettled(() => {
    fetchContactGroups();
  });

  const handleCreate = async () => {
    const name = newName().trim();
    if (!name || creating()) return;
    setCreating(true);
    const group = await createContactGroup(name);
    setCreating(false);
    if (group) setNewName('');
  };

  const handleRename = async (id: number) => {
    const name = editingName().trim();
    if (!name) {
      setEditingId(null);
      return;
    }
    if (await renameContactGroup(id, name)) setEditingId(null);
  };

  return (
    <div class="space-y-4">
      <div class="flex items-center gap-2">
        <input
          type="text"
          class={TEXT_INPUT_CLASS}
          placeholder="New group name, e.g. VIP Clients"
          value={newName()}
          onInput={(e) => setNewName(e.currentTarget.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter') handleCreate();
          }}
        />
        <button
          class="btn-accent h-8 px-3 text-xs font-medium rounded-lg flex items-center gap-1.5 cursor-pointer shrink-0"
          disabled={!newName().trim() || creating()}
          onClick={handleCreate}
        >
          <Plus size={13} />
          <span>Create</span>
        </button>
      </div>

      <div class="max-h-80 overflow-y-auto border border-[#2a3942] rounded-xl divide-y divide-[#2a3942]/50 bg-[#111b21]">
        <Show
          when={contactGroups().length > 0}
          fallback={
            <div class="text-center py-10 text-[#8696a0] text-xs">
              No groups yet. Create one above.
            </div>
          }
        >
          <For each={contactGroups()}>
            {(g) => (
              <div class="p-2.5 px-3 flex items-center justify-between gap-3 text-xs">
                <Show
                  when={editingId() === g.id}
                  fallback={
                    <div class="flex items-center gap-2.5 min-w-0">
                      <span
                        class="w-2.5 h-2.5 rounded-full shrink-0"
                        style={{ background: groupColor(g.id) }}
                      />
                      <strong class="text-[#e9edef] truncate">{g.name}</strong>
                      <span class="text-[10.5px] text-[#8696a0] font-mono shrink-0">
                        {g.member_count} member(s)
                      </span>
                    </div>
                  }
                >
                  <div class="flex items-center gap-1.5 flex-1 min-w-0">
                    <input
                      type="text"
                      class={TEXT_INPUT_CLASS}
                      value={editingName()}
                      onInput={(e) => setEditingName(e.currentTarget.value)}
                      onKeyDown={(e) => {
                        if (e.key === 'Enter') handleRename(g.id);
                        if (e.key === 'Escape') setEditingId(null);
                      }}
                      autofocus
                    />
                    <button
                      type="button"
                      style={{ border: 'none', background: 'transparent' }}
                      class="text-[#00a884] hover:text-[#06cf9c] cursor-pointer p-1"
                      title="Save"
                      onClick={() => handleRename(g.id)}
                    >
                      <Check size={13} />
                    </button>
                    <button
                      type="button"
                      style={{ border: 'none', background: 'transparent' }}
                      class="text-[#8696a0] hover:text-[#e9edef] cursor-pointer p-1"
                      title="Cancel"
                      onClick={() => setEditingId(null)}
                    >
                      <X size={13} />
                    </button>
                  </div>
                </Show>

                <Show when={editingId() !== g.id}>
                  <Show
                    when={confirmDeleteId() === g.id}
                    fallback={
                      <div class="flex items-center gap-1.5 shrink-0">
                        <button
                          class="token-chip-btn"
                          title="Rename group"
                          onClick={() => {
                            setConfirmDeleteId(null);
                            setEditingName(g.name);
                            setEditingId(g.id);
                          }}
                        >
                          <Pencil size={13} />
                        </button>
                        <button
                          class="token-chip-btn"
                          title="Delete group"
                          onClick={() => setConfirmDeleteId(g.id)}
                        >
                          <Trash2 size={13} />
                        </button>
                      </div>
                    }
                  >
                    <div class="flex items-center gap-1.5 shrink-0">
                      <span class="text-[11px] text-[#8696a0]">
                        Delete group? Contacts are kept.
                      </span>
                      <button
                        class="btn-danger h-7 px-2.5 text-[11px] font-medium rounded-md cursor-pointer"
                        onClick={async () => {
                          await deleteContactGroup(g.id);
                          setConfirmDeleteId(null);
                        }}
                      >
                        Delete
                      </button>
                      <button
                        class="btn-cancel h-7 px-2.5 text-[11px] font-medium rounded-md cursor-pointer"
                        onClick={() => setConfirmDeleteId(null)}
                      >
                        Cancel
                      </button>
                    </div>
                  </Show>
                </Show>
              </div>
            )}
          </For>
        </Show>
      </div>

      <div class="flex justify-end pt-3 border-t border-[#222d34]">
        <button
          class="btn-cancel h-8 px-3.5 text-xs font-medium rounded-lg cursor-pointer"
          onClick={props.onClose}
        >
          Close
        </button>
      </div>
    </div>
  );
}
