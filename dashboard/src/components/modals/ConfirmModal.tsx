import { Show } from 'solid-js';
import { AlertTriangle, Trash2 } from '../../icons';

export default function ConfirmModal(props: {
  title: string;
  message: string;
  confirmLabel?: string;
  onConfirm: () => Promise<void> | void;
  onClose: () => void;
}) {
  return (
    <div class="space-y-4">
      <div class="flex items-start gap-4 p-1">
        <div class="w-10 h-10 rounded-xl bg-warning/15 border border-warning/30 text-warning flex items-center justify-center shrink-0">
          <AlertTriangle size={20} />
        </div>
        <div class="min-w-0 flex-1">
          <h4 class="text-sm font-semibold text-text-main mb-1.5">{props.title}</h4>
          <p class="text-xs text-text-muted leading-relaxed">{props.message}</p>
        </div>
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
          class="btn-danger leading-(--text-xs--line-height)"
          onClick={async () => {
            await props.onConfirm();
            props.onClose();
          }}
        >
          <Show when={!props.confirmLabel}>
            <Trash2 size={13} />
          </Show>
          <span>{props.confirmLabel || 'Delete'}</span>
        </button>
      </div>
    </div>
  );
}
