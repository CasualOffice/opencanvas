# 43 — Workspace UI and UX audit

**Status:** Audit 2026-11-29, fixes in progress. Owner request: "the Workspace has a lot of UI and UX issues; fix them."
Tracker rows WSUX-01..WSUX-34. The bar is the approved prototype
([docs/prototypes/workspace/workspace.html](prototypes/workspace/workspace.html), docs/40 §0: "UX first").

**How this was checked.** The live demo https://canvas.casualoffice.org/workspace-demo/ in Chrome (1409 × 802, dark), and the
same build served locally (`pnpm --filter @opencanvas/workspace build:demo`, the editor with `OC_EDITOR_BASE=./`) driven by
Playwright at 1280 × 800 light and dark, 390 × 844, 320 × 700 and 640 × 400 (1280 px at 200 % zoom), with axe (WCAG 2.2 AA)
on every page and a check for sideways scrolling and clipped text. Each prototype frame was captured at actual size and put
side by side with the matching screen. The real binary was not run: every screen is the same React code, and the demo
answers the same API in the browser (`src/demo.ts`); findings that are demo-only say so.

**Severity.** P0: broken, or the owner's explicit complaint. P1: a flow is hard or impossible for some people (phone,
keyboard, screen reader), or the prototype is clearly not met on a main screen. P2: a visible mismatch with the prototype or
a rough edge. P3: wording and polish.

## 1. Findings

Files are under `web/packages/workspace/src/` unless they say otherwise. "Proto" names the frame.

| ID | Sev | Where | Steps | Seen | Expected (proto) | File |
|---|---|---|---|---|---|---|
| WSUX-01 | P0 | New › Folder, file More › Rename and Move to Trash, Members › New team and Add person | Use any of them | The browser's `prompt()` and `confirm()` boxes (owner: "pathetic") | The app's own dialogs, styled like the share dialog (5a): focus trap, Enter and Escape, errors under the field; Move to Trash with an Undo toast, no confirm | shell.tsx, file.tsx, pages.tsx |
| WSUX-02 | P0 | Files, folders, workspaces, sidebar items, empty space | Right-click, or long-press on a phone | The browser's own menu; nothing on a long press; no ⋯ on cards | A menu: Open, Open in new tab, Rename, Move to…, Duplicate, Star, Share, Copy link, Download, Move to Trash; on empty space New…; the same from ⋯, Shift+F10 and a long press (owner request; no frame yet, see §3) | shell.tsx, ui.tsx |
| WSUX-03 | P0 | ⌘K search | ⌘K, type "launch" | "2 results" and an empty list: the results area has no height | Results listed under the filters (6a) | pages.tsx, app.css |
| WSUX-04 | P1 | A file on the phone | Open any file at 390 px | The header shows "Planning ›" and the type tile; the file's name is hidden; four avatars crowd it | Back, folder name above the file name, presence as a count, Share, More (10b) | file.tsx, app.css |
| WSUX-05 | P1 | A file on the phone | Screen reader on the Share button | No accessible name (its label is hidden on phones) | "Share" | file.tsx |
| WSUX-06 | P1 | Share dialog | Open Share on your own file | Your own row has a role menu: you can demote or remove yourself | Your row is plain text "Full access" (5a) | file.tsx |
| WSUX-07 | P1 | File header More menu | Open More, press Escape, or click Share | The menu stays open, also over the share dialog; arrows do nothing | Escape and a click outside close it; arrow keys move (12) | file.tsx |
| WSUX-08 | P1 | Members, dark theme | axe on Members | `color-contrast` on every avatar with no colour (white on light blue) | AA contrast | ui.tsx |
| WSUX-09 | P1 | Home on the phone | Open at 390 and 320 px | A second "Home + New" bar under the phone header; the setup checklist's close button floats in the middle; desktop sections stacked | Phone header, search field, Continue as a row, Favourites and Recent lists, New only in the bottom bar (10a) | shell.tsx, app.css |
| WSUX-10 | P1 | Spreadsheet file | Open "Launch budget" | The sidebar stays open | The sidebar starts collapsed for spreadsheets, ⌘\ shows it (13c) | main.tsx |
| WSUX-11 | P1 | Any dialog whose page re-renders (Invite people) | Type in the e-mail field | Focus and selection jump back to the first field on each render | Focus moves in once, on open | ui.tsx |
| WSUX-12 | P2 | Cards, list, file header | Star a file | The star stays hollow: the rule targets `svg.i`, Lucide's class is `lucide` | A filled amber star (3a) | proto.css |
| WSUX-13 | P2 | Settings › Backups (demo) | Open it | "This server keeps its data in MySQL or MariaDB…" | The SQLite page with Back up now (9a) | demo.ts |
| WSUX-14 | P2 | Home (demo) | Open a file, go back | Every opened file becomes "Priya, Just now" and moves to the top of Recently edited | Opening is not editing | demo.ts |
| WSUX-15 | P2 | Sidebar | Look under Workspaces and More | No "+" (New workspace) by Workspaces, no Templates | Both (3a) | shell.tsx |
| WSUX-16 | P2 | Home, folders | The bar above the files | A type filter only | Sort: Last edited, Name, Created (3a); the type filter stays (13b) | shell.tsx |
| WSUX-17 | P2 | Home header | Look right | Only New | Notifications bell, then New (3a) | shell.tsx |
| WSUX-18 | P2 | Sidebar tree | Tab into it, use arrows; open a file in a folder | Plain links, arrows do nothing; the file's folder is not opened or marked | ARIA tree: Up and Down move, Right opens, Left closes (12); the open file's place is shown | shell.tsx |
| WSUX-19 | P2 | Keyboard | Press G then H, or S on a card | Nothing | G then H / R / F / T go to Home, Recent, Favourites, Trash; S stars (12) | main.tsx, shell.tsx |
| WSUX-20 | P2 | Sidebar top | Click "Acme ⇅" | Nothing; it looks like a menu | Undefined in the prototype (one organisation per deployment): owner decision, §3 | shell.tsx |
| WSUX-21 | P2 | Share dialog | Open it | No Share button by the role; every avatar the same blue; the inherited row has no way to its source | Share button (5a); people in their colours; "Change in workspace" on inherited rows | file.tsx |
| WSUX-22 | P2 | Template dialog (C) | Press C | No place picker; templates do not show their type | "Create in" select in the footer; each template shows its type (3b) | shell.tsx |
| WSUX-23 | P2 | Settings | Open it | Pages without icons, in another order; "Sharing and links", "Sign-in"; no AI page | Icons; General, Branding, Sign-in and SSO, Sharing, Storage, E-mail, Backups, AI, About (9a) | pages.tsx |
| WSUX-24 | P2 | Trash and Members on the phone | Open at 390 or 320 px | Restore, Reset sign-in and Suspend are off-screen; the table scrolls sideways | Actions reachable without sideways scrolling | pages.tsx, app.css |
| WSUX-25 | P3 | Settings on the phone and at 200 % | Open it | The page list scrolls sideways with no hint; About is cut off | The list wraps or shows it scrolls | app.css |
| WSUX-26 | P2 | File More menu | Open More on a spreadsheet | Download as Word and Markdown | Exports for the type: `.xlsx` first, CSV, PDF (13c); PNG, SVG (13d); CSV (13e). The engine's `Action_Export` has only document formats (FTY-06): §3 | file.tsx |
| WSUX-27 | P2 | Spreadsheet file | Open "Launch budget" | A "Spreadsheet" title row above the toolbar | The toolbar directly under the Workspace header (13c, 13g) | editor (sheet app mode) |
| WSUX-28 | P3 | Members › Invites | Open the tab | Role "member" in lower case; date as 12/6/2026; counts unlike 8a's pills | "Member"; "Expires 6 Dec"; pill counts | pages.tsx |
| WSUX-29 | P3 | Settings › General | "Members create workspaces" on | The line under it reads "Off: only admins can." | A line that is true in both states | pages.tsx |
| WSUX-30 | P3 | Demo banner on the phone | Open at 390 px | Four lines, 90 px, over every page | One short line with the link | main.tsx, app.css |
| WSUX-31 | P3 | Inbox | An item with no file | Links to `#`, which in the demo goes Home | Not a link | pages.tsx |
| WSUX-32 | P3 | Setup checklist | Home as an admin | "Finish setting up", "Choose sign-in rules" | "Finish setting up Acme", "Choose sign-in methods" (3a) | shell.tsx |
| WSUX-34 | P2 | Members | Open Members and teams | Text buttons "Reset sign-in" and "Suspend" on each row; your own role a disabled menu; teams as plain text; no sign-in column, no search or role filter | A ⋯ menu per row, your role as text, team pills, a Sign-in pill, search and "All roles" (8a) | pages.tsx |
| WSUX-33 | P3 | Favourites | Open it | "Starred files, in the order you starred them" over a list sorted by last edit | A hint that matches the order | shell.tsx |

## 2. Fix log

Each fix has a test that was seen failing first: Playwright in `e2e/specs/ws-demo.spec.ts` (run with
`cd e2e && npx playwright test -c demo.config.ts --workers=2`, no Rust build).

- **WSUX-01, WSUX-02, WSUX-07, WSUX-11** (batch 1). `ui.tsx`: `Modal` takes `onSubmit` (Enter submits), focuses once, keeps
  a layer stack so only the top dialog or menu takes Escape and Tab, and returns focus; `AskDialog` and `ChooseDialog`
  (inline errors: "Give it a name.", "Pick someone.") through `useDialogs()`; `MenuHost` and `useContextMenu()` for
  right-click, Shift+F10, the context-menu key and a 500 ms long press (a bottom sheet on phones), with arrows, Home, End,
  type-ahead and Escape. `actions.tsx`: one set of actions for files, folders, workspaces and sidebar places, used by the
  menus, the ⋯ buttons and the file header's More menu. Move to Trash shows "moved to Trash" with Undo; a new folder opens
  in the tree. The demo API gained folder rename, move and trash, workspace rename and file move, as the server has.
  Tests: `WSUX-01: the source never calls prompt, confirm or alert`, `… use in-app dialogs …` (prompt, confirm and alert
  stubbed to record calls), `WSUX-02: right-click …`, `… ⋯ button and Shift+F10 …`, `… long press on the phone …`.
- **WSUX-03, 04, 05, 06, 08, 10, 12, 13, 14** (batch 2). Search: the app's screen-reader class was also called `.sr`,
  the prototype's name for a search result, so every result was a 1 px box; it is `.sr-only` now. Phone file header:
  the folder above the name, presence as a count, the star in More, Share named. The share dialog shows your own role as
  text. Avatars without a colour take one of six AA-safe colours by name, and the initials are white or near-black,
  whichever reads better. A spreadsheet hides the sidebar until you leave it (⌘\ shows it). Starred stars are filled
  (the rule now targets Lucide's `svg`). Demo: Settings › Backups has its SQLite page, and opening a file no longer marks
  it edited. Tests: `WSUX-03` … `WSUX-14` in ws-demo.spec.ts.
- **WSUX-09, 15, 16, 17, 18, 19, 33** (batch 3). Phone Home is 10a: no second bar, a search field, the checklist with
  its close button in the top row, Continue as a row that scrolls sideways, then Favourites and Recent as lists (rendered
  only on phones, so the page has one copy of each file). The sidebar has New workspace (a dialog; `POST /workspaces`)
  and Templates. Home has the bell and Sort (Last edited, Name, Created; the server's cards now carry `createdAt`).
  The workspaces are an ARIA tree with one tab stop: Up, Down, Home, End, Right opens or goes in, Left closes or goes up;
  the chevrons and ⋯ there are for the mouse. An open file marks its folder (`aria-current="location"`) and opens its
  workspace. G then H / R / F / T and S on a card work, and single-key shortcuts stay off while a dialog or menu is open
  (C used to open the template dialog from a menu's type-ahead). Favourites' hint matches its order.
- **WSUX-21..25, 28..32, 34** (batch 4). Share dialog: a Share button that adds the one match or invites a typed
  e-mail, and "Change in workspace" (or folder) on inherited rows. Template dialog: "Create in" picks any workspace or
  folder, and every template shows its type. Settings: 9a's order with icons (General, Branding, Sign-in, Sharing,
  Storage, E-mail, Backups, About). Members as 8a: search, role filter, team and sign-in pills, your role as text, a ⋯
  menu per row (Reset sign-in, Suspend), count pills on the tabs. Trash keeps Restore on screen on phones (the purge
  countdown moves under the name). No page scrolls sideways at 320 px: the bars and the settings page list wrap.
  Wording: invites "Member", "Expires 5 Dec"; the members-create line; a one-line demo banner on phones; inbox items
  about no file are not links; "Finish setting up Acme", "Choose sign-in methods". Tests: `WSUX-21` … `WSUX-28..32`.
- **WSUX-27** (batch 5, editor). In app mode a spreadsheet file has no "Spreadsheet" title row: the toolbar, formula
  bar, grid and tabs sit right under the host's header (13c); read-only keeps a slim row that says "View only". A database
  file hides its block header (name and row count), so it opens on its views (13e); the whiteboard already had no title
  row (13d) and the test keeps it that way. `web/packages/sheet/src/SheetBlock.tsx`, `web/packages/editor/src/styles/app.css`;
  test `WSUX-27` in ws-demo.spec.ts.

## 3. For the owner

Things the prototype does not define, or that need a contract change, so they are not built from this audit:

1. **Context menus and the Move dialog (WSUX-02)** were built on the owner's request with the prototype's menu and
   dialog styles; there is no frame for them yet. A frame (desktop menu, phone sheet, Move to…) should be added to
   the prototype for approval.
2. **The organisation switcher (WSUX-20).** One organisation per deployment (§0.7), so "Acme ⇅" has nothing to switch to.
   Options: an organisation menu (settings, sign out, about), or no chevron.
3. **Typed exports (WSUX-26).** 13c–13e list `.xlsx`, CSV, PNG and SVG first; the engine exports only document formats
   through `Action_Export` (FTY-06). Until then the menu offers PDF and the OpenCanvas file for non-documents.
4. **Settings › AI (WSUX-23).** 9a shows the engine's provider status; the Workspace API has no call for it yet.
