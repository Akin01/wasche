# Wasche Web Dashboard

> Modern client-side SPA (SolidJS v2 + Kobalte + Vite 8 + TypeScript 7 + Tailwind CSS v4) embedded directly within the Wasche Rust binary for WhatsApp chats, campaigns, contacts, account pairing and media editing.

---

## Architecture

The dashboard is built natively on **Vite 8** and **SolidJS v2** (`solid-js` / `@solidjs/web` 2.0.4, `@kobalte/core` 2.0.0, `@solidjs/vite-plugin`):

- **Ultra-Fast 500ms Compilation**: Native Vite SPA architecture builds 20x faster with zero SSR overhead.
- **Frame-0 SWR Hydration**: Active accounts hydrate synchronously from `localStorage` with zero latency before background REST calls complete.
- **Embedded Asset Serving**: The production build (`dist/`) is embedded directly into the Rust executable at compile time via `rust-embed` and served by the daemon on `http://127.0.0.1:3030` (`WASCHE_WEB_PORT`; there is no fallback port).
- **Theme Tokens & Layers**: Every color is a role-named Tailwind `@theme` token, and hand-written CSS (shared recipes such as `icon-btn`, `menu-item`, `tree-row`) lives in `@layer components`, so utilities win without `!`.
- **Real-Time Polling & Reactive Signals**: Monitored queues, typing indicators, run logs, and delivery statistics update smoothly without page reloads.
- **Auto-Focused Active Runs**: Initiating or re-running a broadcast automatically switches the view to the **Run Logs** tab and focuses the running run for real-time delivery monitoring.

## Directory Structure

```text
dashboard/
├── src/
│   ├── components/
│   │   ├── Dashboard.tsx            # Main layout controller and view switcher
│   │   ├── Header.tsx               # Top navigation bar with active account status
│   │   ├── Sidebar.tsx              # Navigation rail and account indicators
│   │   ├── CampaignsView.tsx        # Broadcast campaigns table, live search bar, status pills, row actions (duplicate)
│   │   ├── CampaignDetailView.tsx   # Lightweight orchestrator for campaign tabs
│   │   ├── ContactsView.tsx         # Group tree, contact table, bulk group assignment, import
│   │   ├── DevicesView.tsx          # Multi-account pairing, connection manager and history sync per number
│   │   ├── FullHistorySyncPanel.tsx # Device card: ask the phone for every chat's history since a date
│   │   ├── HistorySyncProgress.tsx  # Device card: progress of the history the phone is sending
│   │   ├── LinkHistoryField.tsx     # How far back the phone sends history when a number is linked
│   │   ├── Modals.tsx               # Lightweight dialog orchestrator
│   │   ├── ToastContainer.tsx       # Reactive toast notification alerts
│   │   ├── store.ts                 # Central SolidJS reactive signals & API actions
│   │   ├── types.ts                 # Shared TypeScript interfaces and enums
│   │   ├── groups.ts                # Deterministic contact-group badge colors
│   │   ├── GroupTree.tsx            # Keyboard-navigable contact group tree (Contacts page and recipient picker)
│   │   ├── DeviceTree.tsx           # "Devices" tree filtering contacts by linked account
│   │   ├── MaskedPhone.tsx          # Animated ASCII mask over phone numbers and JIDs, click to reveal
│   │   ├── ColorPicker.tsx          # Saturation/brightness field, hue strip and HEX/RGB/HSL input
│   │   ├── DelayRangeFields.tsx     # Delay between messages: presets and shortest/longest fields
│   │   ├── SenderNameHint.tsx       # Warns when {sender_name} renders empty for a sender
│   │   ├── Segmented.tsx            # Segmented control / tab bar with a sliding indicator
│   │   ├── TipButton.tsx            # Icon button with a tooltip on hover and focus
│   │   ├── PanelResizeHandle.tsx    # Separator of resizable, collapsible side panels
│   │   ├── resizablePanel.ts        # Width and collapsed state of those panels
│   │   ├── import/                  # Shared spreadsheet import helpers
│   │   │   ├── spreadsheet.ts       # Lazy SheetJS parsing, header normalization, column auto-detection
│   │   │   ├── countries.ts         # Searchable country list for the default country code
│   │   │   └── ImportFields.tsx     # Shared file/paste, column mapping, and preview controls
│   │   ├── chats/                   # Chats page
│   │   │   ├── ChatsView.tsx        # Chat list beside up to three open chat panes
│   │   │   ├── ChatTree.tsx         # Groups / Personal chat list per account, pinned chats
│   │   │   ├── ChatDetail.tsx       # One chat pane: header, messages, composer, info drawer
│   │   │   ├── ChatMessages.tsx     # Windowed message history with jumps and date dividers
│   │   │   ├── ChatComposer.tsx     # Text, emoji, photos, videos and documents; drop and paste
│   │   │   ├── ChatFindBar.tsx      # Search in one chat
│   │   │   ├── MessageSearchResults.tsx # Message matches across every stored chat
│   │   │   ├── MessageMenu.tsx      # Copy, edit, delete for everyone / for me
│   │   │   ├── MessageTicks.tsx     # Sent, delivered, read and played ticks
│   │   │   ├── ChatMediaViewer.tsx  # Full-size photos and videos (HD when available)
│   │   │   ├── GroupChatInfo.tsx    # Group details and community
│   │   │   ├── GroupChatMembers.tsx # Owner and admins, then members
│   │   │   ├── PersonalChatInfo.tsx # Contact details and contact groups
│   │   │   └── ChatAvatar.tsx, InfoRows.tsx, chatDrag.tsx, format.ts # Shared chat helpers
│   │   ├── campaign-detail/         # Decomposed campaign detail views
│   │   │   ├── CampaignMacroCards.tsx
│   │   │   ├── CampaignContactsTab.tsx
│   │   │   ├── CampaignTemplateTab.tsx
│   │   │   ├── CampaignRunLogsTab.tsx
│   │   │   ├── TemplateField.tsx    # Template editor marking known and unknown variables in place
│   │   │   ├── VariablePalette.tsx  # Contact, Sender and Imported variables with their values
│   │   │   ├── AttachmentViewer.tsx # Full-size view of the preview's photos
│   │   │   └── StatusChip.tsx       # Recipient and delivery-log states (Typing dots)
│   │   └── modals/                  # Decomposed modal dialog views
│   │       ├── AddAccountModal.tsx
│   │       ├── QrScanModal.tsx
│   │       ├── PairPhoneModal.tsx
│   │       ├── DirectMessageModal.tsx
│   │       ├── AddContactsModal.tsx
│   │       ├── ImportContactsModal.tsx
│   │       ├── ImportRecipientsModal.tsx
│   │       ├── CreateCampaignModal.tsx
│   │       ├── DuplicateCampaignModal.tsx
│   │       ├── RenameModal.tsx
│   │       ├── ConfirmModal.tsx
│   │       ├── VideoTrimmerModal.tsx
│   │       ├── PhotoStudioModal.tsx
│   │       └── shared.ts
│   ├── styles/
│   │   └── global.css               # Dark theme color variables and animations
│   ├── icons.tsx                    # Native SolidJS v2 SVG icon components
│   └── index.tsx                    # Application bootstrap & DOM mount entry
├── public/                          # Static brand icons, logos, and wallpapers
├── index.html                       # Single-page application HTML entrypoint
├── vite.config.ts                   # Vite configuration: Solid plugin, Tailwind v4, /api proxy to the daemon
└── package.json
```

---

## Development & Build Commands

All commands are run from the `dashboard/` directory:

| Command                 | Description                                                              |
| :---------------------- | :----------------------------------------------------------------------- |
| `pnpm install`          | Installs frontend dependencies.                                          |
| `pnpm dev`              | Starts Vite on `http://localhost:3000`, proxying `/api` to the daemon.   |
| `pnpm build`            | Compiles the production SPA to `dist/` (required before `cargo build`).  |
| `pnpm preview`          | Serves the local `dist/` build preview.                                  |
| `pnpm run lint`         | Runs `oxlint` high-performance linter across all dashboard source files. |
| `pnpm run lint:fix`     | Runs `oxlint --fix` to auto-fix linting issues.                          |
| `pnpm run format`       | Formats all source files in place with `oxfmt` (~100ms).                 |
| `pnpm run format:check` | Verifies formatting compliance with `oxfmt --check`.                     |

---

## Key UI Modules & Features

1. **Multi-Sender Account Pooling Popover**: Interactive selector in `CampaignDetailView` allowing operators to pool multiple linked WhatsApp numbers (`account_id: "Grlossy, sales"` or `"all"`) with live status dots, phone numbers, and one-click selection.
2. **Delay Between Messages**: The campaign card edits the delay in a popover with Fast (10–20 s), Balanced (20–45 s) and Careful (45–90 s) presets plus shortest / longest fields with inline validation; New campaign uses the same fields and estimates messages per hour.
3. **Real-Time Campaign Table Search**: Instant client-side filtering on `CampaignsView` across campaign names, sender accounts, and statuses with dynamic item counters.
4. **Automated Live Run Logs Focusing**: Re-running or launching a campaign automatically shifts tabs to **Run Logs** and locks onto the active `running` execution run.
5. **WhatsApp Photo Studio**: Interactive in-browser canvas editor supporting cropping, rotating, doodling with color palette, and text caption stamps.
6. **Video Trimmer Studio**: Filmstrip scrubber with millisecond precision, keyframe capture, audio mute toggle, and automated WhatsApp 16 MB rate control enforcement.
7. **Contact Groups**: A group tree beside the contact table, with "All contacts" at the root and each group with its member count. Groups are created and renamed (F2) in place, recolored (C) from a popover with ten preset swatches, an automatic color and a custom color picker, and deleted (Del) after confirming in a popover; the tree supports arrow-key navigation. On wide screens the panel is resizable (drag the divider between panel and table, or focus it and use Left/Right, Shift for bigger steps, Home/End for min/max; double-click resets to 232 px) and collapsible to a rail that shows the selected group (header button, Enter on the divider, or drag past the minimum width); width and collapsed state persist in `localStorage`. Select rows to add them to a group (or a new one), remove them from the selected group, or delete them; each row also has a delete action, and deleting asks for confirmation first. Group badges on each contact use the group's color and jump to that group. The campaign recipient picker uses the same tree as a filter, and Select all takes every contact matching the search, account and group.
8. **CSV / Excel Import**: Import contacts from `.csv`, `.xlsx`, `.xls`, or pasted numbers with column mapping, preview, and auto-grouping into an existing or new group. The default country code for local `0…` numbers is picked from a searchable country list (by name, ISO code, or calling code); it remembers the last choice and otherwise suggests the country of the first linked account's number. Campaigns import recipients the same way; extra columns become template variables shown as clickable `{key}` pills in the Template tab. SheetJS and the importers are code-split and load only when an import opens.
9. **Masked Phone Numbers**: Each digit of a phone number or JID is drawn as a drifting ASCII dot (`·` `•` `●`), with its own pattern per number; `+` and `@s.whatsapp.net` stay readable. Clicking a masked number decodes it left to right and reveals it (and its JID) across the dashboard until the page reloads; clicking again hides it. One shared clock (about 7 frames per second) animates the masks on screen, holds the rest still, and stops when none is visible or when the system asks for reduced motion. Dropdown options show the same mask as static text, not clickable.
10. **Device Tree**: Below the group tree, a "Devices" tree lists each linked WhatsApp account with a connection dot and its contact count (`GET /api/contacts/accounts`). Selecting one filters the table by that account, together with the selected group, and shows a removable chip in the table header. Same keyboard model as the group tree. The toolbar's account dropdown is shown only while the side panel is collapsed.
11. **Chats**: The Chats page lists each linked number's chats under **Groups** and **Personal** tabs and opens up to three side by side (Ctrl/Cmd+click, the split button, or drag a chat onto a pane's edge; drag a pane header or press Alt+Shift+Left/Right to reorder). Chats can be pinned. History loads as you scroll either way, keeps at most 400 messages on screen, and jumps to quotes, dates and **Jump to latest**. The list filter also searches every stored message, and Ctrl/Cmd+F searches one chat. Your messages show ticks, and group ticks open **Message info**; unread counts follow the phone, and opening a chat never sends read receipts (**Mark as read** does). The composer sends text, photos, videos and documents, dropped or pasted, with the Photo Studio and Video Trimmer. Messages can be deleted for everyone or for you, and edited within 15 minutes. The URL (`/chats?kind=…&account=…&jid=…`) restores the open chat, and open panes come back after a reload. The list draws only the rows in view.
12. **History Sync on the Device Card**: Each number's card asks its phone for a full history sync (30 days, 90 days, a year, or since a date), shows the phone's answer, and shows a progress bar while history arrives. Adding an account and the QR screen choose how much history the phone sends at linking.
13. **Duplicate & Send to New**: **Duplicate** (campaign header and every campaign row) copies a campaign into a draft, with or without its target contacts. Contacts added to a campaign that already has targets are marked **New** until a run sends to them, and a finished campaign can message only them with **Send to new (N)**.
14. **Template Editor**: Variables are marked in the message as you type; an unknown one opens a card (hover, or Tab with the caret in it) to replace it with a close match, rename it, or remove it everywhere. The variable palette groups Contact, Sender (`{sender_name}`, `{sender_first_name}`, `{device_name}`) and Imported variables with their values for the first recipient or sender and how often each is used. Photos in the message preview open full size.

## License

Licensed under the **Apache License, Version 2.0**.
