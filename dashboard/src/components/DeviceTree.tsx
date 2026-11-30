import { createSignal, For, Show } from 'solid-js';
import { ChevronDown, Smartphone, Users } from '../icons';

export interface DeviceItem {
  id: string;
  /** Contacts linked to this account. */
  count: number;
  online: boolean;
  /** Human status shown as the row tooltip, e.g. "Connected". */
  status: string;
}

const OPEN_STORAGE_KEY = 'wasche_device_tree_open';
const ROOT_KEY = 'all';

function readOpenState(): boolean {
  try {
    return localStorage.getItem(OPEN_STORAGE_KEY) !== '0';
  } catch {
    return true;
  }
}

const ROW_CLASS =
  'w-full flex items-center gap-2 h-10 sm:h-8 px-2 rounded-lg text-xs text-left cursor-pointer outline-none transition-colors focus-visible:ring-2 focus-visible:ring-accent/70';

/**
 * Linked devices (WhatsApp accounts) as a two-level tree: "All devices" at the root, each
 * account a leaf with its contact count. Selecting a leaf filters the contacts to that account.
 * Same WAI-ARIA tree keyboard model as the group tree.
 */
export default function DeviceTree(props: {
  devices: DeviceItem[];
  /** Selected account id, or `'all'`. */
  selected: string;
  onSelect: (accountId: string) => void;
  totalCount: number;
}) {
  const [open, setOpen] = createSignal(readOpenState());
  const [focusKey, setFocusKey] = createSignal<string | null>(null);
  let treeRef: HTMLUListElement | undefined;

  const visibleKeys = () => (open() ? [ROOT_KEY, ...props.devices.map((d) => d.id)] : [ROOT_KEY]);

  /** The one item reachable with Tab: the last focused item, else the selection. */
  const tabStop = () => {
    const visible = visibleKeys();
    const key = focusKey();
    if (key && visible.includes(key)) return key;
    return visible.includes(props.selected) ? props.selected : ROOT_KEY;
  };

  const setOpenPersisted = (value: boolean) => {
    setOpen(value);
    try {
      localStorage.setItem(OPEN_STORAGE_KEY, value ? '1' : '0');
    } catch {}
  };

  const focusItem = (key: string) => {
    setFocusKey(key);
    treeRef?.querySelector<HTMLElement>(`[data-key="${CSS.escape(key)}"]`)?.focus();
  };

  const select = (key: string) => {
    setFocusKey(key);
    props.onSelect(key);
  };

  const handleKeyDown = (e: KeyboardEvent, key: string) => {
    const keys = visibleKeys();
    const idx = keys.indexOf(key);
    switch (e.key) {
      case 'ArrowDown':
        if (idx < keys.length - 1) focusItem(keys[idx + 1]);
        break;
      case 'ArrowUp':
        if (idx > 0) focusItem(keys[idx - 1]);
        break;
      case 'Home':
        focusItem(keys[0]);
        break;
      case 'End':
        focusItem(keys[keys.length - 1]);
        break;
      case 'ArrowRight':
        if (key !== ROOT_KEY) return;
        if (!open()) setOpenPersisted(true);
        else if (props.devices.length > 0) focusItem(props.devices[0].id);
        break;
      case 'ArrowLeft':
        if (key === ROOT_KEY) setOpenPersisted(false);
        else focusItem(ROOT_KEY);
        break;
      case 'Enter':
      case ' ':
        select(key);
        break;
      default:
        return;
    }
    e.preventDefault();
  };

  const rowStateClass = (selected: boolean) =>
    selected
      ? 'bg-[#2a3942] text-text-main font-semibold'
      : 'text-[#d1d7db] hover:bg-[#202c33] font-normal';

  return (
    <div class="flex flex-col min-h-0">
      <div class="flex items-center px-2 pb-2 h-8">
        <span id="device-tree-label" class="text-xs font-semibold text-text-main">
          Devices
        </span>
      </div>

      <ul ref={treeRef} role="tree" aria-labelledby="device-tree-label" class="space-y-0.5">
        <li role="none">
          <div
            data-key={ROOT_KEY}
            role="treeitem"
            aria-level={1}
            aria-expanded={open() ? 'true' : 'false'}
            aria-selected={props.selected === ROOT_KEY ? 'true' : 'false'}
            tabindex={tabStop() === ROOT_KEY ? 0 : -1}
            class={`${ROW_CLASS} ${rowStateClass(props.selected === ROOT_KEY)}`}
            onClick={() => select(ROOT_KEY)}
            onKeyDown={(e) => handleKeyDown(e, ROOT_KEY)}
          >
            <button
              type="button"
              tabindex={-1}
              aria-hidden="true"
              class="w-4 h-4 shrink-0 flex items-center justify-center text-text-muted hover:text-text-main cursor-pointer border-none! bg-transparent! p-0!"
              onClick={(e) => {
                e.stopPropagation();
                setOpenPersisted(!open());
              }}
            >
              <ChevronDown
                size={13}
                class={`transition-transform duration-150 ${open() ? '' : '-rotate-90'}`}
              />
            </button>
            <Users size={13} class="shrink-0 text-text-muted" />
            <span class="flex-1 min-w-0 truncate">All devices</span>
            <span class="tabular-nums text-[11px] text-text-muted">{props.totalCount}</span>
          </div>

          <Show when={open()}>
            <ul role="group" class="mt-0.5 ml-[15px] pl-2 border-l border-[#2a3942] space-y-0.5">
              <For
                each={props.devices}
                fallback={
                  <li role="none" class="px-2 py-1.5 text-[11px] text-text-muted">
                    No linked devices yet.
                  </li>
                }
              >
                {(d) => (
                  <li role="none">
                    <div
                      data-key={d.id}
                      role="treeitem"
                      aria-level={2}
                      aria-selected={props.selected === d.id ? 'true' : 'false'}
                      aria-description={d.status}
                      tabindex={tabStop() === d.id ? 0 : -1}
                      class={`${ROW_CLASS} ${rowStateClass(props.selected === d.id)}`}
                      title={`${d.id}: ${d.status}`}
                      onClick={() => select(d.id)}
                      onKeyDown={(e) => handleKeyDown(e, d.id)}
                    >
                      <span class="relative shrink-0 flex">
                        <Smartphone size={13} class="text-text-muted" />
                        <span
                          aria-hidden="true"
                          class={`absolute -right-0.5 -bottom-0.5 w-1.5 h-1.5 rounded-full ring-2 ring-card ${
                            d.online ? 'bg-accent' : 'bg-danger'
                          }`}
                        />
                      </span>
                      <span class="flex-1 min-w-0 truncate">{d.id}</span>
                      <span class="tabular-nums text-[11px] text-text-muted">{d.count}</span>
                    </div>
                  </li>
                )}
              </For>
            </ul>
          </Show>
        </li>
      </ul>
    </div>
  );
}
