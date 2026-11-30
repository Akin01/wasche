# Wasche Web Dashboard

> Modern client-side SPA (SolidJS v2 + Vite 8 + TypeScript 7 + Tailwind CSS v4) embedded directly within the Wasche Rust binary for monitoring WhatsApp campaigns, account pairing, and media editing.

---

## Architecture

The dashboard is built natively on **Vite 8** and **SolidJS v2** (`@solidjs/web`):

- **Ultra-Fast 500ms Compilation**: Native Vite SPA architecture builds 20x faster with zero SSR overhead.
- **Frame-0 SWR Hydration**: Active accounts hydrate synchronously from `localStorage` with zero latency before background REST calls complete.
- **Embedded Asset Serving**: The production build (`dist/`) is embedded directly into the Rust executable at compile time via `rust-embed`, serving on `http://127.0.0.1:3030` (with automatic port discovery fallback).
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
│   │   ├── CampaignsView.tsx        # Broadcast campaigns grid, live search bar, and status pills
│   │   ├── CampaignDetailView.tsx   # Lightweight orchestrator for campaign tabs
│   │   ├── ContactsView.tsx         # Group tree, contact table, bulk group assignment, import
│   │   ├── DevicesView.tsx          # Multi-account pairing and connection manager
│   │   ├── Modals.tsx               # Lightweight dialog orchestrator
│   │   ├── ToastContainer.tsx       # Reactive toast notification alerts
│   │   ├── store.ts                 # Central SolidJS reactive signals & API actions
│   │   ├── types.ts                 # Shared TypeScript interfaces and enums
│   │   ├── groups.ts                # Deterministic contact-group badge colors
│   │   ├── GroupTree.tsx            # Keyboard-navigable contact group tree (Contacts page and recipient picker)
│   │   ├── import/                  # Shared spreadsheet import helpers
│   │   │   ├── spreadsheet.ts       # Lazy SheetJS parsing, header normalization, column auto-detection
│   │   │   └── ImportFields.tsx     # Shared file/paste, column mapping, and preview controls
│   │   ├── campaign-detail/         # Decomposed campaign detail views
│   │   │   ├── CampaignMacroCards.tsx
│   │   │   ├── CampaignContactsTab.tsx
│   │   │   ├── CampaignTemplateTab.tsx
│   │   │   └── CampaignRunLogsTab.tsx
│   │   └── modals/                  # Decomposed modal dialog views
│   │       ├── AddAccountModal.tsx
│   │       ├── QrScanModal.tsx
│   │       ├── PairPhoneModal.tsx
│   │       ├── DirectMessageModal.tsx
│   │       ├── AddContactsModal.tsx
│   │       ├── ImportContactsModal.tsx
│   │       ├── ImportRecipientsModal.tsx
│   │       ├── CreateCampaignModal.tsx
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
├── vite.config.ts                   # Vite configuration with SolidJS v2 and Tailwind v4
└── package.json
```

---

## Development & Build Commands

All commands are run from the `dashboard/` directory:

| Command                 | Description                                                              |
| :---------------------- | :----------------------------------------------------------------------- |
| `pnpm install`          | Installs frontend dependencies.                                          |
| `pnpm dev`              | Starts local Vite development server on `http://localhost:3000`.         |
| `pnpm build`            | Compiles the production SPA to `dist/` (required before `cargo build`).  |
| `pnpm preview`          | Serves the local `dist/` build preview.                                  |
| `pnpm run lint`         | Runs `oxlint` high-performance linter across all dashboard source files. |
| `pnpm run lint:fix`     | Runs `oxlint --fix` to auto-fix linting issues.                          |
| `pnpm run format`       | Formats all source files in place with `oxfmt` (~100ms).                 |
| `pnpm run format:check` | Verifies formatting compliance with `oxfmt --check`.                     |

---

## Key UI Modules & Features

1. **Multi-Sender Account Pooling Popover**: Interactive selector in `CampaignDetailView` allowing operators to pool multiple linked WhatsApp numbers (`account_id: "Grlossy, sales"` or `"all"`) with live status dots, phone numbers, and one-click selection.
2. **Anti-Ban Jitter Delay Range Editor**: Inline editor directly on the macro card allowing operators to adjust minimum and maximum delay seconds (e.g. 5s – 15s) with live toast feedback.
3. **Real-Time Campaign Table Search**: Instant client-side filtering on `CampaignsView` across campaign names, sender accounts, and statuses with dynamic item counters.
4. **Automated Live Run Logs Focusing**: Re-running or launching a campaign automatically shifts tabs to **Run Logs** and locks onto the active `running` execution run.
5. **WhatsApp Photo Studio**: Interactive in-browser canvas editor supporting cropping, rotating, doodling with color palette, and text caption stamps.
6. **Video Trimmer Studio**: Filmstrip scrubber with millisecond precision, keyframe capture, audio mute toggle, and automated WhatsApp 16 MB rate control enforcement.
7. **Contact Groups**: A group tree beside the contact table, with "All contacts" at the root and each group with its member count. Groups are created and renamed (F2) in place, recolored (C) from a popover with ten preset swatches, an automatic color and a custom color picker, and deleted (Del) after confirming in a popover; the tree supports arrow-key navigation. On wide screens the panel is resizable (drag the divider between panel and table, or focus it and use Left/Right, Shift for bigger steps, Home/End for min/max; double-click resets to 232 px) and collapsible to a rail that shows the selected group (header button, Enter on the divider, or drag past the minimum width); width and collapsed state persist in `localStorage`. Select rows to add them to a group (or a new one), remove them from the selected group, or delete them; each row also has a delete action, and deleting asks for confirmation first. Group badges on each contact use the group's color and jump to that group. The campaign recipient picker uses the same tree as a filter, and Select all takes every contact matching the search, account and group.
8. **CSV / Excel Import**: Import contacts from `.csv`, `.xlsx`, `.xls`, or pasted numbers with column mapping, preview, and auto-grouping into an existing or new group. The default country code for local `0…` numbers is picked from a searchable country list (by name, ISO code, or calling code); it remembers the last choice and otherwise suggests the country of the first linked account's number. Campaigns import recipients the same way; extra columns become template variables shown as clickable `{key}` pills in the Template tab. SheetJS and the importers are code-split and load only when an import opens.
9. **Masked Phone Numbers**: Each digit of a phone number or JID is drawn as a drifting ASCII dot (`·` `•` `●`), with its own pattern per number; `+` and `@s.whatsapp.net` stay readable. Clicking a masked number decodes it left to right and reveals it (and its JID) across the dashboard until the page reloads; clicking again hides it. One shared clock (about 7 frames per second) animates the masks on screen, holds the rest still, and stops when none is visible or when the system asks for reduced motion. Dropdown options show the same mask as static text, not clickable.
10. **Device Tree**: Below the group tree, a "Devices" tree lists each linked WhatsApp account with a connection dot and its contact count (`GET /api/contacts/accounts`). Selecting one filters the table by that account, together with the selected group, and shows a removable chip in the table header. Same keyboard model as the group tree. The toolbar's account dropdown is shown only while the side panel is collapsed.

## License

Licensed under the **Apache License, Version 2.0**.
