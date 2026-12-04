import { For } from 'solid-js';
import { toasts } from './store';
import { Check, AlertCircle, HelpCircle } from 'lucide-solid';
import type { ToastItem } from './types';

/** Whole class names, so no class is glued together from parts. */
const TOAST_CLASS: Record<ToastItem['type'], string> = {
  success: 'toast-success',
  error: 'toast-error',
  info: 'toast-info'
};

export default function ToastContainer() {
  return (
    <div id="toastContainer" class="toast-container">
      <For each={toasts()}>
        {(toast) => (
          <div class={['toast-item', TOAST_CLASS[toast.type]]}>
            <span class="flex items-center shrink-0">
              {toast.type === 'success' ? (
                <Check size={16} class="text-accent" />
              ) : toast.type === 'error' ? (
                <AlertCircle size={16} class="text-danger" />
              ) : (
                <HelpCircle size={16} class="text-info" />
              )}
            </span>
            <span class="flex-1 leading-snug">{toast.message}</span>
          </div>
        )}
      </For>
    </div>
  );
}
