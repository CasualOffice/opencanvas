# Changelog

All notable changes to OpenCanvas are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/spec/v2.0.0.html). Day-by-day detail and the evidence for
each change are in the integration log of [the tracker](docs/10-EXECUTION-TRACKER.md).

## [Unreleased]

## [0.4.6] - 2026-12-30

AI writes on the canvas like a person: a named cursor, text typed out while you watch, and a say over every
change. Connect your own AI app with a token, or give a bot its own account. Pages use smaller text.

Upgrading: database migrations run at start-up (engine 0016; Workspace 0004 and 0005). In the Workspace, people
can make AI tokens unless you set `WS_AI_TOKENS=off`; `OC_AI=off` turns all AI and MCP off.

Known limit: a page may show pictures from other sites, also when an AI wrote it, and opening the page fetches
them. See the Workspace guide, 6a.

### Security

- An agent shares a page only when the person asking may share it too, and never accepts itself or another agent as
  that person. Hosts with a `/files/{id}/shares` callback must check the new `asker` field (docs/05).
- Unknown agent keys are limited for each address and no longer block apps that are connected; a limited request
  answers 429, and 503 when the host is down, instead of "invalid token".
- Markdown with many unclosed `**`, `*`, `_`, `~~` or links is read in linear time.
- One person or agent makes at most 20 pages an hour over MCP (`creates_per_hour`).


### Added

- **Your own AI can write a page while you watch.** Over MCP, an AI app can make a page
  (`canvas_create`), fill it section by section (`canvas_write`) and say when it is done
  (`run_finish`). The page shows what is still to come and who is writing, with Stop, Keep and
  Undo all. Text a person wrote or changed is only ever suggested on, and those suggestions can now be
  reviewed without the built-in assistant.
- **You can watch an AI write.** It has a cursor with its name, and its text is typed out as you watch, cell by
  cell in tables. A suggestion strikes the old words where they stand and shows them once.
- **Agents as users (OpenCanvas Workspace).** Accounts for your bots, made on the command line or with the admin
  API: someone asks, the agent makes the page and shares it with them. While it works for a person it
  reaches only what both may open.
- **AI can use everything on a canvas.** Over MCP, and in the built-in assistant, AI can now make and change
  callouts, toggles, columns, nested lists, mentions, dates, colours, charts, embeds and files;
  spreadsheets with formulas and formats (`sheet_read`, `sheet_write`); database fields, formulas,
  relations, rollups, views and notes (`db_update`); and whiteboards with every library shape,
  connectors, and draw.io or Excalidraw source (`board_update`). `canvas_guide` tells it how.
  `canvas_read` has a new `annotated` format that can be written back unchanged.
- API operations for the same: `updateDatabase`, `updateBoard`, `readSheets`, `writeSheet`, `setPage`,
  `resolveComment`.
- Markdown import reads callouts (`> [!NOTE]`), toggles (`<details>`), nested lists, `<u>`, `<mark>` and line
  breaks.
- **Connect your own AI app with a token (OpenCanvas Workspace).** Make one under
  **You › AI apps**, with `admin ai-token create` or `/api/ws/me/ai-tokens`, and paste its configuration into
  the app; no sign-in screen. It can be read only, it expires, and `WS_AI_TOKENS=off` turns this off.
- `[host.ai] name` (Workspace: `WS_AI_NAME`) sets what AI is called on the pages.

### Changed

- Pages use smaller text, titles, icons and margins; phones keep 16 px text. Charts keep their text size on wide
  pages instead of growing with them.
- Workspace: **You** is now three pages, laid out like Settings: Profile, Sign-in and security, AI apps.
- Signed callbacks without a callback token no longer send an empty `Authorization: Bearer` header.

### Fixed

- A database opened as a spreadsheet keeps what you type in the moment before the two are linked; it was replaced by
  the old value.
- Workspace: secondary buttons were drawn as misaligned pills, an icon sat under the hide-sidebar button, and
  the text of a setting was squeezed beside its field on phones.
- Accepting an AI suggestion that replaces, deletes or adds blocks now changes the page. Before, it was
  marked accepted and nothing happened. If the text changed since, the suggestion is not applied and you
  are told. A suggestion with several changes now names all of them.
- "People here now" no longer counts an AI as a person.

## [0.4.5] - 2026-12-28

The pad with a mouse: pages use the full width, right click opens the block menu, and typing no longer
replaces blocks or links. Plus the live Workspace demo and a preview of plugins (off by default).

### OpenCanvas Workspace

- **Try the Workspace in your browser.** The website has a live Workspace demo at
  `/workspace-demo/` ("Try the Workspace" on the home page, the Workspace page, the header and the
  footer): Acme's General and Welcome workspaces with a document, a spreadsheet, a whiteboard and a
  database, members, teams, Trash and history. New files of all four types, sharing with a public
  link, search, members and settings all work, with nothing saved and no server: the Workspace's
  API is answered in the browser (`pnpm --filter @opencanvas/workspace build:demo`) and files open
  in the editor's demo in app mode. A banner says so and gives the `docker run` line (WS-25).
- Accessibility fixes in the Workspace found by the demo's axe check: secondary text contrast, the
  sidebar's workspace list roles, the expand button's target size, and the default accent no
  longer overriding the dark theme's.

### Editor

- Temporary canvases: the header says "Temporary" once, with "Not saved" as the save status. Clicking
  the status no longer claims that every change saves on its own: it says the canvas is not saved
  anywhere and to download a copy (UX-11).
- The "/" menu works with a mouse again: a left click picks a block when "/" is typed on the
  last line (it closed the menu instead), a category's blocks stay open while the pointer moves to
  them, a right click picks an option ("@" list too), and "Browse all blocks" sits in the menu (INS-02).
- Pages use the full width of the window by default. Turn *Full width* off in the ⋯ menu for the
  narrow page; that choice is remembered (UX-10).
- Typing right after creating a database or whiteboard no longer replaces it (UX-01).
- Right click on a text block opens its menu; Shift + right click gives the browser's. *Turn into*
  folds, so Delete is in sight on a laptop screen (UX-04, UX-05).
- New columns start in the first column; the formatting toolbar no longer shows up without selected
  text; the table handle no longer covers the line above; and smaller fixes (UX-02..09).
- Space on a selected canvas link, pressed while the page is still loading, no longer deletes the link
  (LINK-Q1).
- The editor's `#demo` takes `app=` (a typed sample file in app mode), `new=1` (an empty file of
  that type), `chrome=host` (no top bar, as `[host.editor] chrome = "host"`) and `name=`.

### Plugins (preview for v0.5, ADR-083)

- Plugin packages: `.ocplugin` zips with a `plugin.json` that names every file with its sha384 and
  what the plugin adds (blocks, database views, commands, importers, exporters, automation actions,
  integration providers) and may do (permissions in plain names). A package with one changed byte,
  an extra or missing file, or a path out of the package is refused (PLUG-01).
- Signatures and the signed index: a publisher's Ed25519 signature and the marketplace's
  countersignature over the manifest; a registry `index.json` signed along an offline root and an
  online timestamp key, with a version (older ones are refused) and an expiry (stale ones are
  refused), carrying publishers' keys and revocations (PLUG-02).
- `oc-plugin` CLI: `keygen`, `pack`, `pack-block` (a v0.2 block package as a plugin), `sign`,
  `verify`, `root` and `registry build`.
- The plugin store (`OC_PLUGINS_CONFIG`, `[host.flags] plugins`): the operator connects
  registries (the marketplace always with both signatures; private registries with one key or, if
  the operator says so, unsigned packages; signed offline bundles over `file://`), decides whether
  server plugins may run (off by default) and sets ceilings. Every node checks the signed indexes
  every 30 minutes, refuses older or expired ones, and checks every installed package again at
  start; a revoked plugin is switched off within the hour. Refusals show in the manager and on
  `/healthz` (PLUG-03).
- Host admin API `/api/v1/plugins` and `perms.plugins: "admin"` in the launch token: install with
  explicit consent to every permission, per-host policy (who installs, sources, server plugins,
  allowed origins, ceilings, automatic updates), updates that add a permission wait for an admin,
  roll back, on/off, pin, uninstall, uploads, and people's requests. Plugin blocks reach sessions
  like `OC_BLOCKS_DIR` packages (PLUG-06).

## [0.4.4] - 2026-11-28

OpenCanvas Workspace by CasualOffice ships as an image (`ghcr.io/casualoffice/opencanvas-workspace`);
every release now carries an install script, SHA256SUMS and the Helm chart. The whiteboard UX pass
(context menu, tool lock, style panel and rotation, selection and smart guides, quick-connect,
frames and Present, export and copy as image, templates, cursors and Follow, a centred tool bar),
the knowledge graph view, and fixes: the / menu inserts where you typed, a click below the last
block puts the caret there, empty Workload explains itself, and the link picker search limit.

### OpenCanvas Workspace

- Every release tag now publishes the Workspace image `ghcr.io/casualoffice/opencanvas-workspace`
  (`:<version>`, and `:latest` for final releases) for linux/amd64 and linux/arm64, built natively
  per architecture with a build-provenance attestation, and its crate SBOM is attached to the
  release. Try it with
  `docker run -p 8080:8080 -v opencanvas:/data ghcr.io/casualoffice/opencanvas-workspace` (WS-21).
- The Workspace image now copies every web package's manifest (block-sdk, client and sheet were
  missing); `tools/check-dockerfile.py` checks the Workspace Dockerfile as well as the engine's.
- The Workspace guide, `docs/42-WORKSPACE-GUIDE.md`: install, first-run setup code, invites,
  passkeys, sharing, public links, backups, upgrades and every `WS_*` setting. A Workspace section
  in the README, a Workspace page on the website with a home-page section and navigation links, and
  the guide as a docs page (WS-24).

### Fixed

- Flaky CI (RLB-04): the sample hosts write their metadata and stored files atomically, so the
  browser tests no longer read a half-written `meta.json`; WOPI and session tests read `isNew`
  from the session or, when the session answered first, from the room's join message; WAL test
  rooms no longer collide when two are made in the same millisecond; the live block repeat test
  names its block per run.
- Bench nightly: first-screen budgets are per machine. The nightly runner's fixture S budget is
  1,600 ms, from its measured baseline (1,191 ms); the reference machine keeps 1,000 ms.
### Added

- The knowledge graph in the editor (GRAPH-02/03, to the approved prototype; with
  `[host.flags] links`): the Graph button opens the local graph beside the canvas (depth 1-3, block
  nodes on request), and Open full graph (or the host's `Action_OpenGraph`) shows every canvas you
  can open, with filters for spaces, link kinds, blocks, orphans and last update, colour by space
  or update, search that highlights and dims, a hover card, selection with Open, Local graph and
  Pin, and drag to pin (pins stay in your browser). The layout runs in a Web Worker and stops when
  it settles. The same canvases are a sortable list (L), with CSV; the graph is one Tab stop with
  arrow keys, Enter, Space and P, and announces each move. On a phone the list comes first. The
  graph loads only when opened.
- Whiteboard: Wrap in frame (⇧F or the context menu) puts a frame around the selection; a frame's
  menu has Zoom to frame and Delete frame and contents; the frame a dragged shape will join is
  outlined; Copy link to shape copies `#block=<id>&shape=<id>` and opens the board at that shape
  (`UI_BlockLink` and `Action_ScrollToBlock` take an optional `shapeId`, docs/05 §4); Enter renames
  a selected frame; the board's ? list and the editor's keyboard shortcuts list the new keys. The
  site, README and docs/29 §9 describe the whole whiteboard UX pass (BRD-21).
- Whiteboard: one Export dialog for PNG and SVG with a background (none, light or dark; light by
  default and remembered per person), the colours to draw for when transparent, a 1×, 2× or 3× scale
  for PNG, and what to export (the whole board, the selection or one frame). Copy as PNG (⇧⌘C) and
  Copy as SVG are in the board menu and the dialog; where the browser can't copy images, it says so
  and offers Download (BRD-20).
- Whiteboard: frames (F). A frame is a named area drawn under everything; a shape joins the frame
  its centre is dropped in, moving a frame moves what is in it, and deleting a frame keeps its
  contents. Double-click the name (or F2) to rename. Frames are listed by the zoom controls, and
  Present (⇧P) shows them one at a time, full screen (BRD-21).
- Whiteboard: an empty board shows how to start (draw, double-click to type, N for a sticky note,
  F for a frame, ? for all shortcuts) and three starters: Retrospective, Flowchart and Brainstorm,
  each one Undo step. People who can only view see "This board is empty" (BRD-23).
- Whiteboard: working together. Others' cursors carry their name (it fades after a few seconds
  still), their selections show in their colour, and their avatars sit at the top of the board:
  pick one to Follow their view or Go to their cursor. Panning, zooming or Esc stops following.
  Only awareness is used, never the document (BRD-24).

## [0.4.3] - 2026-11-28

Fixes the release container: since 0.4.0 the image build failed because the Dockerfile did not
copy the spreadsheet package manifest, so no 0.4.0-0.4.2 container was published. 0.4.3 is 0.4.2
with that fix, and the pre-push check now verifies the Dockerfile covers every web package.

## [0.4.2] - 2026-11-28

Partial sync completed: spreadsheets load as parts, the session answers before a large file has
opened, a clean close keeps a large canvas split for a fast reopen (50 MB reopen about 2 s), the
editor renders a canvas once on open, and the client-id rule refuses only foreign clocks. Also the
v0.5 links and backlinks preview (off unless the host enables links) and whiteboard bug fixes.
No configuration changes; migration 0014 (link edges) runs at start-up.

### Fixed

- Whiteboard: a sticky note or text placed with the mouse takes typing at once. Before, its editor
  closed straight away and the typed letters switched tools (BRD-05, docs/41 D1).
- Whiteboard: Escape while typing keeps the text, as other whiteboards do; Undo takes it back (BRD-06).
- Whiteboard: dragging with the rectangle, ellipse, diamond or sticky note tool sizes the shape
  (Shift keeps it square); a click still places one of the default size (BRD-07).
- Diagram: the auto-layout preview bar sits whole at the bottom of the window. A class name shared
  with the phone tab bar had put it half off the top (BRD-08).
- Diagram: auto-layout keeps what is drawn inside a frame (a dashed or labelled rectangle) in that
  frame and records it as the frame's member; connector ends drawn on a shape are bound to it and
  follow it; text is laid out by its real size, so it no longer lands on other shapes (BRD-09).
- Whiteboard: the shape toolbar moves clear of the board's own buttons and zoom pill (BRD-10).
- Diagram: the Libraries chooser fits short windows and scrolls, with Done always visible (BRD-11).
- Whiteboard and diagram: a shape added from the shapes panel or with the keyboard goes to the
  free spot nearest the middle of the view instead of on top of other shapes (BRD-12).
- Diagram: Commands (⌘K) can align, distribute, ungroup, bring to front, send to back and run
  auto-layout for the selection (BRD-13).
- Demo: the status says "Demo · not saved" instead of "Saved", because the demo saves nothing (BRD-14).
- Diagram: library shapes without text are named by their label ("Cylinder", not "cylinder") (BRD-15).
- Diagram on a phone: the options sheet no longer offers Mermaid import, which is not built (BRD-16).

## [0.4.1] - 2026-11-28

Spreadsheet cell comments and collaborative undo, floating linked charts, Timeline and Workload
finishing touches, faster large-sheet edits, a smaller first load, SBOMs on every release, and the
slow-host crash drill passing on MySQL. Upgrade from 0.4.0 by replacing the binary or image; no
migrations or configuration changes.

### Added

- OpenCanvas Workspace settings: Branding (accent colour, sign-in page message), E-mail (SMTP settings, password
  write-only), Backups ("Back up now": a consistent database copy and every file in the data volume), and the admins' setup
  checklist on Home. CI builds the Workspace image and records its size, start time and memory at rest
  (`scripts/workspace/image-smoke.sh`).
- OpenCanvas Workspace passkeys (WS-06): sign in with a passkey (also from the e-mail field's autofill), create an account
  from an invite with a passkey only, and add or remove passkeys on your page. ES256 keys; challenges are single use and
  expire after 5 minutes.
- App views for typed files (FTY-03..05): a spreadsheet file opens in the sheet's full-screen view, a whiteboard in the
  board's, a database fills the page; none offers a way back to a document view. A host that draws its own file header sets
  `[host.editor] chrome = "host"` (no editor top bar) and opens panels with `Action_OpenPanel`. The file records its type
  (manifest and `search.json` `type`), the session answers `app`, and the editor reports a fallback with `UI_AppMode`.
  The Workspace uses all of it: no second header inside a file, and Comments, History and downloads in its own header.
- Typed files (docs/05 §2f, FTY-02): a launch token's `file.type` (`spreadsheet`, `whiteboard`, `database`) opens the
  editor in app mode (`&app=` in its fragment, no template picker), and a new typed file starts as one spreadsheet, board or
  database block. An unknown type is refused with `400 TYPE_INVALID`; `/hosting/capabilities` lists `fileTypes`. The
  full-page app chrome for each type follows.
- OpenCanvas Workspace web app (`web/packages/workspace`, served at `/ws/`): first-run setup, sign-in, sign-up from an
  invite, Home with the typed New menu (Document, Spreadsheet, Whiteboard, Database), grid and list views, the workspace and
  folder tree, favourites, recent and shared, a file page with the Workspace header around the editor, the share dialog with
  public-link options, ⌘K search, Trash, an inbox, members and teams, settings, and the phone layout. An image definition and
  a production compose file are in `deploy/workspace/`.
- OpenCanvas Workspace back end (`crates/oc-workspace`, binary `opencanvas-workspace`, ADR-085): the Workspace host and the
  engine in one process on one port, talking only through the host contract. First-run setup with a six-word setup code
  (skipped from the same machine), accounts with Argon2id passwords, sessions, CSRF checks and lockout, invite links,
  admin reset links, workspaces, folders, teams, typed files, sharing with inheritance, organisation and public links
  (admin-configurable: allowed, highest role, expiry, password), search from `search.json`, Trash with retention and
  version history with thinning. Every access change is sent to the engine's role API, so open sessions follow at once.
- OpenCanvas Workspace (docs/40, ADR-085): files are typed (owner decision 8). Design only for now: the host contract gains
  `file.type` and app mode (docs/05 §2f: a spreadsheet, whiteboard or database file opens full screen as its one root
  block), and the Workspace prototype adds frames 13a–13j (the New menu with types, typed icons, the spreadsheet, whiteboard
  and database apps, phone versions, a sheet in a document versus a spreadsheet file) for the owner's approval.

- Spreadsheet (SHEET-07, frame 6): comments on cells. A corner mark shows a thread; hover,
  Ctrl+Alt+M, the cell menu, the toolbar or the phone action bar opens it. Threads are anchored to
  row and column ids, so they follow their cell through inserts, moves and sorts.
- Spreadsheet: undo reverts only your own step. A cell someone changed since keeps their value, and
  a toast says so ("Undid your fill. 1 cell kept Sam's newer value").
- Spreadsheet (9b): Merge and Wrap text in the phone Aa sheet.
- Charts (4h): "Chart from selection" makes a chart that floats over the sheet next to the range.
  It follows the range live, moves by dragging its handle or with the arrow keys, and "Copy to
  canvas" places a linked chart block.
- Timeline (DB5-01): drag a task to another person's row in Workload to reassign it; Weeks and
  Months grouping on phones; the frame 6b "Jump to" panel when the visible range is empty;
  Timeline and Workload variants in the insert menu (`/timeline`, `/gantt`, `/workload`).
- Links between canvases (LINK-01..03, ADR-081; off until a host sets `[host.flags] links`): a
  `canvasLink` node links a canvas, a block or a row; the server keeps a link index of ids only
  (`link_edges`, migration 0014, SQLite, MySQL and MariaDB), written only after the host
  acknowledged a save. `GET /api/v1/files/{fileId}/backlinks` and the MCP tool
  `canvas_backlinks` list the canvases that link to one, with the sentence around each link,
  checked with the host's new optional `POST /access/batch` (else `POST /access` per file):
  canvases the reader cannot open are left out and not counted. Backfill with
  `POST /api/v1/links/index`, drop a deleted file's links with `DELETE /api/v1/links/files/{id}`.
  Exports write canvas links as links to `[host.links] url_template`. Both API clients have the
  new operations. Redis-only storage refuses `links = true`.
- The link graph (GRAPH-01, ADR-082): `GET /api/v1/graph` and the MCP tool `canvas_graph` answer
  the canvases around one canvas (depth 1-3) or the most-connected canvases, with every canvas
  checked with the host before it is shown or expanded, so a canvas the reader cannot open never
  connects two others. 30 s cache per person, 10 a minute (2 full).
- Links in the editor (LINK-01/04/05, to the approved prototype; with `[host.flags] links`): type
  `[[` to link a canvas from the host's search and your recent canvases, `#` to link one of its
  headings, databases or rows, or paste one of the host's URLs. Links show the canvas's current
  title, and "No access", a struck-through deleted canvas or a missing block when that is so.
  Resting on a link (or Space on a selected one) previews it. Every canvas ends with "Linked
  from": the canvases that link here, grouped, with the sentence around each link, filters by
  kind and block, and only canvases you can open; headings with backlinks get a "Linked from"
  chip that opens the side panel on that heading. "Unlinked mentions" lists canvases that name
  this one without a link, with Link (as you, in that canvas) and Undo. All of it loads on its
  own after the canvas (initial JS +0.6 KB for the node).
- "Linked from" in the top bar's More options menu, and a Comments / Linked from tab row in the
  side panel. A canvas's `meta.aliases` (other names) is included in `search.json` and in the
  search for unlinked mentions. Editors older than 0.5 can no longer delete canvas links: their
  update is refused and they are asked to reopen the canvas.

### Fixed

- Workspace prototype: icons after the first sprite block (folder, home, share, bell and others) did not render, because the
  sprite's `</svg>` was closed early.
- Spreadsheet: a merge that crosses a frozen pane's edge is one grid cell (it was two, with the
  same id), and the frozen pane's edge line shows through it.
### Changed

- One edit in a large spreadsheet is much faster: only the cells it can change are read back,
  and the workbook recalculates incrementally (100,000 rows: about 100 ms before, 12 ms after
  the first edit).
- The editor's first screen loads less code (initial JS 299.3 → 288.5 KB gzip): the file, image,
  link card and embed views, the top bar menus, mention and paste menus, dialogs and pickers load
  on their own.

### Security

- Every release carries CycloneDX SBOMs for the server's crates and the web packages. The
  dependency update policy is written down in [docs/38](docs/39-DEPENDENCY-UPDATES.md).

### Verified

- The crash drill with a slow host passes at full size on MySQL 8.4 as well as SQLite.
### Changed

- The editor renders a canvas once when it opens, not twice, and gives blocks without ids their
  ids after the first screen: the editor's mount after the document arrives is 35-43% shorter
  (PSYNC-BUG-3).
- Partial sync: a canvas reopened at the version it was saved at opens from the room's kept
  split instead of reading and cutting the file again (the 50 MB benchmark canvas: 1.3 s to its
  first screen on a reopen), and the session no longer waits for a large file to be read
  (`isNew` can be `null`; the room says it on the socket). PSYNC-BUG-2.
- Partial sync: spreadsheets load as their own parts, as databases and boards do, so a canvas
  with large spreadsheets opens faster. Charts of a spreadsheet follow its part. Reload any
  editor tab left open across the upgrade (PSYNC-05).

### Fixed

- Partial sync: the one-client-id-per-document rule now refuses only items at clocks another
  document was given. An editor that loaded a database during server work had its sync reply
  refused (PSYNC-BUG-4).

## [0.4.0] - 2026-11-28

Spreadsheets, advanced databases (formulas, relations, rollups, Timeline and Workload) and linked
charts; partial sync on by default; performance and reliability. Release notes:
[docs/37](docs/37-RELEASE-v0.4.0.md).

### Upgrading to 0.4

- **Partial sync is on by default** (`[host.flags] partial_sync`, ADR-076, docs/05 §2c-bis):
  databases and boards load as subdocuments. Editors before 0.4 are closed with 4426 on such
  rooms ("reopen the canvas" loads the current editor). Deploy the 0.4 editor with the 0.4 server,
  or set `partial_sync = false` for hosts that embed an older editor or a client without
  `caps=subdoc`. Files, the API, MCP, exports and `search.json` are unchanged. Migration 0012 (WAL
  per document id) runs at start-up.

### Changed

- Large canvases open faster in the editor (PSYNC-A1): block ids for a document without them (an
  import, a generated file) are assigned 200 blocks at a time in idle time, not in one
  transaction with a step per block (Tiptap compared its changed ranges in quadratic time; on the
  50 MB benchmark canvas that was most of the load), and the browser lays out only the text
  blocks near the screen (`content-visibility`).

- Partial sync is complete and on by default: rooms on the Redis WAL and on Redis-only storage
  split too (a stream per part, part snapshots in Redis), a part's edits reach the WAL as they
  happen under memory durability, Find searches every database and board (it loads the parts
  while there is a query), a room opens a large canvas by cutting the stored state as it is (no
  whole document in memory), and a main-document edit that reaches the room during a whole view
  no longer deletes parts' items (found by the new partial sync fuzz test).

### Added

- **Timeline and Workload views for databases** (DB5-01): a Gantt chart over start and end dates (or
  a duration) with day to quarter zoom, dependencies from a "Blocked by" relation created on demand,
  a toast that shifts dependents when a task moves past them, the critical path, milestones, a No
  dates tray, drag to move, resize and link, a bar menu and full keyboard use; a Workload view of
  people against weeks; on phones the Timeline is a list by week.
- The public demo (`#demo`, "Sprint 42 planning") now shows the v0.4 blocks: a launch budget
  spreadsheet with formulas and formats, a chart linked to it, and the backlog with Start,
  Estimate and Blocked by for its Timeline and Workload views.

- Spreadsheet blocks on the server (SHEET-03, ADR-080): Markdown, HTML, Word, `.ocanvas`
  (`document.json`, `search.json`), `GET …/blocks/{blockId}` and MCP `canvas_read` show a
  spreadsheet as tables of the values the grid displays, computed with opencalc's engine;
  `POST /v1/import?format=xlsx|ods` turns a workbook into a Spreadsheet block (host
  `import_formats`), and `GET /v1/export/sheet/<sheetId>.xlsx` exports one. The `sheets` root
  stays in the main document under partial sync for now.

- **Spreadsheet block** (SHEET-04, ADR-080, prototype v04 frames 1-5): "Spreadsheet" in the insert
  and / menus (`core.spreadsheet`). A virtualized grid with column letters, row numbers, a name box
  and a formula bar; Excel keyboard (typing replaces, F2 edits, Enter/Tab move, Ctrl+arrows, Shift
  extends, Ctrl+A, Home/End, PageUp/PageDown, Delete); formulas computed by the opencalc engine in
  WASM, loaded with the first sheet; sheet tabs (add, rename, delete); insert, delete, resize and
  freeze rows and columns from the header menus; fill handle, copy and paste with Excel and Google
  Sheets, number formats, bold, italic, colours, alignment, filters and full screen
  (Ctrl+Shift+E). Edits sync live through Yjs; other people's selections show in their colour.
- Spreadsheet block (SHEET-07): merge cells, borders, wrap text, find and replace (Ctrl+F / Ctrl+H
  with Excel's wildcards), a warning before deleting rows or columns that formulas use, Ctrl-drag
  on the fill handle, moving, hiding and unhiding rows and columns, and tab colours and order.
  The matcher, border placements and merge rule are ported from OpenCalc.
- Spreadsheet import keeps formatting (SHEET-08): `.xlsx` and `.ods` files keep bold, italic,
  strikethrough, text and fill colours, alignment, number formats (currency, percent, number,
  scientific, date, decimals), column widths and row heights, and `.xlsx` export writes them.
  "Import" in the editor takes Excel and OpenDocument files. Team templates copy their
  spreadsheets, and the block validator knows the `spreadsheet` node. A 100,000-row sheet
  opens on the server in about half a second (indexed id lookups, one recalculation on open).
- Spreadsheet block on phones, view only and offline (SHEET-06, frames 9-10): a double tap edits
  in the formula bar with a row of insert keys, an action bar (copy, paste, fill, clear, Aa) and
  round handles to extend the selection; viewers select, copy, filter for themselves and see sums
  with nothing to edit; a change from someone else that turns formulas into `#REF!` is named in a
  toast with Show.
- **Linked chart block** (SHEET-06, frame 4h, `core.chart`, node `chart`): "Chart" in the insert
  and / menus, "Chart from selection" in the spreadsheet toolbar and cell menu, and "Chart" in a
  database's menu. Column, line, area, pie, donut and scatter charts of a sheet range (the computed
  values; the range follows inserted rows) or of a database grouped by a field with count, sum,
  average, min or max. It redraws when the data changes, for everyone; a title (automatic, "Total by
  Category"), legend and axis labels are set in its side panel; a data table is always there for
  screen readers and shown with the table button; light and dark themes. Plain SVG, loaded on
  demand (not in the editor's initial JS). Markdown, HTML and Word exports write the charted
  values as a table.
- **Database ⇄ spreadsheet** (SHEET-06, frame 8a): "Open as spreadsheet…" on a database either
  views it live (fields as typed columns, edits written back to the records, free columns on the
  right for formulas) or converts a copy into a new Spreadsheet block; "Convert to database" in the
  spreadsheet's cell menu turns the selected range into a database (types detected as for CSV).

- Nextcloud Talk (TALK-01): post a canvas to a conversation as a card (posting never grants
  access; the dialog offers to share the file with the conversation), open it beside the chat or
  call, in a sidebar tab on narrow windows, full screen, or full screen with a call tile on a
  phone. A temporary meeting canvas per call: participants read only once the call ends, the
  moderator saves it to the Talk folder (posted back) or discards it, and it is discarded after 10
  minutes without an answer. Guests are read only unless the moderator allows editing and never
  save or download. Moderator tools: guests can edit, lock canvas, Follow me, save to Files.
- Editor host messages for "Follow me": `Action_FollowView {on}` and `UI_ViewBlock {blockId}`,
  and `Action_ScrollToBlock {follow: true}` scrolls without the flash (docs/05 §4).
- Board tool bar for narrow boards, 200% zoom and large text (UX4-01): tools and the zoom pill in one
  bottom row, so they never overlap; tools that do not fit move into "More" (Pan first), measured
  on the board's own width, and the zoom pill becomes one "100%" button last. Keyboard: one Tab
  stop for the tools and one for zoom, arrow keys inside. "Tools on the left" in More puts the
  tools in a rail (a personal setting, off by default). The tool order is now Select, Sticky note,
  Pen, Text, Rectangle, Arrow, Ellipse, Diamond, Pan.
- Backup and restore (RLB-03, docs/13): a runbook for SQLite, MySQL/MariaDB and Redis,
  `scripts/restore-drill.sh`, and a restore epoch. Start once with `OC_RESTORED=1` after a
  restore. Devices revoked after the backup stay revoked (every offline copy is dropped once),
  and schedule slots due before the restore are skipped instead of running twice. Migration
  0013 adds the `restore_epoch` table.
- Crash drills (RLB-01, docs/13 "Crash drills"): `scripts/crash-drill.sh` kills the server
  with `kill -9` during edits, during in-flight saves and during migrations, on SQLite and
  MySQL/MariaDB, and checks that no acknowledged edit is lost. A reduced drill runs nightly.
- Formula engine (DB4-01/02, ADR-078): `crates/oc-formula`, one typed engine native in the server and
  WASM in the editor (lazy). Spreadsheet-like syntax `prop("Price") * prop("Qty")`, function names in
  any case stored upper case, errors as values (`#TYPE`, `#REF`, `#DIV/0`, `#CYCLE`, `#LIMIT`),
  limits of 4 KB, depth 64 and a step budget. Exports, `search.json`, `queryRows` and MCP `db_query`
  carry computed values (DB4-10). `[host.flags] formulas` turns on adding the new field types.
- Formula, relation and rollup fields in databases (DB4-03/04/06): formula editor with autocomplete and
  errors as you type, error cells with their reason, sums that skip errors; relations two-way on one
  canvas with a row picker; rollups (count, sum, percent checked, earliest, latest) with a dash when
  nothing relates; links to a deleted database kept for 30 days.
- Editing a cell in a large database re-reads only that row (DB100K: 100,000 rows x 30 fields keep
  16.7 ms frames while editing; each edit cost about half a second before).
- Large tables and boards (DB4-07/08): from 1,000 rows the table and board are virtualized, with a
  sticky header, frozen title column, Go to row (Ctrl+G), sorting in a worker, Select all N and bulk
  edit undone as one step, and a card list with long-press selection on phones.
- Partial-sync placeholders (PSYNC-03) to the prototype: sized from the block header, "Loading" after
  400 ms, retry with a countdown, "Not on this device" offline.
- Fixed: a new formula field's editor stayed on "Loading formulas…" when the database had no formula
  field yet.
- Fixed: the editor's CSP blocked the formula engine's WebAssembly; `script-src` now adds
  `'wasm-unsafe-eval'` (compiling WebAssembly only; `eval` and inline script stay blocked).
- Fixed: on phones a long press on a row selected it and the release deselected it; a new field
  turned into a formula kept the name "Text"; avatar initials now meet 4.5:1 on light colours.

- Benchmarks page on the site (BENCH-05): every result in `bench/results/` with its hardware, store and
  load mix beside the numbers; `local` runs marked as such. `/metrics` adds `oc_alloc_allocated_bytes`
  and `oc_alloc_resident_bytes`. The server raises its soft open-file limit to the hard limit at start
  (PERF-11).

- Flaky-test policy (RLB-04, docs/13 "Flaky tests"): a tracker row and a root-cause fix for every
  flake, no timeout raises, a dated quarantine list that must be empty at release. A reliability
  nightly runs the Rust tests five times (`scripts/repeat-tests.sh`) and the browser suite with
  `--repeat-each=3`; CI runs new or changed specs five times.
- Benchmark results after PERF-11/12: X10K short passes (p99 ≤ 64 ms per bucket, was 11.3 s);
  R1K short at `OC_MAX_PEERS=1000` (scenario now sets it) passes latency (p99 ≤ 81 ms) and fails
  its RSS drift rule (docs/36 §4.1).
- Partial sync in the editor (PSYNC-03/04, ADR-076; still behind `[host.flags] partial_sync`,
  off by default): the editor sends `caps=subdoc`, loads each database and board as its own
  document when it comes within a screen of the viewport (the block's skeleton until then),
  releases it two minutes after it leaves, undoes across the text and every block in one stack,
  and an offline copy keeps and replays every part. Find, automation, block duplication and
  diagram import reach block data through one accessor. A split room saves the same
  `document.json` and `search.json` as a whole one. Rooms under memory durability (the default)
  split too.

- Partial sync, server groundwork (PSYNC-02, ADR-076; nothing changes for users yet, the room
  does not split documents): `oc_model::parts` splits a canvas into a main document and one part
  per database and board **keeping every Yjs item id**, and flattens the parts back to the format v1
  update byte for byte (property tests; checked on the 50 MB fixture, where the main document
  holds 6.7 MB against 737 MB for the whole). The WAL keeps rows per document id (migration 0012:
  `room_updates.doc_id`, `room_part_snapshots`).
- Partial sync in the room (PSYNC-02, ADR-076), behind `[host.flags] partial_sync` (**off by
  default**; leave it off until the 0.4 editor ships): databases and boards become subdocuments on
  the room socket (message type 101, docs/15 §3.2), loaded when a connection asks, the role checked
  per request, evicted when unheld; the API, MCP, history, templates, AI tools, automation and saves
  work on a whole view flattened with the original item ids, so saves stay `.ocanvas` format v1.
  Editors without `caps=subdoc` are closed with 4426 on a split room. Room memory on the 50 MB fixture with 20 viewers (caps=subdoc, first page, no edits; release build, Apple M4, local; one process per figure, test-process RSS): split room opened from its WAL 220 MB (a high-water mark: opening walks every part once, one at a time, to index its ids) against 4,401 MB for the same room whole (2,382 MB in a second run), 5-9%, under the 30% bar (tests/partial_sync.rs room_memory_on_the_fixture).

### Fixed

- After a restart with a slow host, rooms reopen and save at full speed (RLB-01c): a room no
  longer holds one of the `OC_ROOM_LOADS` slots while the host answers its file request.
- Spreadsheet safety (SEC-62..64): `.xlsx` imports are read with server limits (64 MiB inflated,
  200,000 cells, no recalculation, 250,000 rows and columns in all) off the async workers, two at
  a time; a Spreadsheet block whose formulas take longer than 2 s to compute shows its inputs in
  saves, exports and reads instead of stalling them; "Who can see this" tells nothing to someone
  who cannot open the live file.
- Dependency audit (DEP-01): `jsonwebtoken` 12 and `p256` 0.14 remove rsa 0.9 (RUSTSEC-2023-0071) and
  crypto-bigint 0.5 (RUSTSEC-2026-0387), which the offline-grant signing key went through (SEC-61);
  `resvg` 0.50 removes the unmaintained rustybuzz and ttf-parser (font fallback checks glyphs with
  `skrifa`). An empty HS256 host secret is now refused as no key.

- Overload never answers 500: while rooms recover after a restart (more than
  `OC_ROOM_LOAD_QUEUE`, default 32, waiting to load) or when no database connection is free,
  launches, session lookups and WebSocket upgrades answer 503 with a `Retry-After` of 1-5 s.
  The browser launch shows "Reconnecting…" and posts again; the editor waits out
  `Retry-After` for up to 60 s instead of showing an error (RLB-01b).
- A launch that failed after its token was recorded (database timeout, server killed
  mid-launch) spent the token, so every retry was refused as a replay. The token is now spent
  last (SEC-59).
- Partial sync (off by default): one client id writing both the main document and a block's
  document made the whole view drop the block's content (SEC-54); block edits now count
  against the document size limit (SEC-55).
- A release refused to start on a database a newer release had migrated, so a downgrade needed
  a manual database step; migrations it does not know are now ignored (they are additive;
  RLB-08, docs/13 "Upgrades and downgrades").
- After a restart on MySQL/MariaDB, launches failed with 500 for about 20 s while every room
  reopened at once (connection pool exhausted). Rooms now load at most 8 at a time
  (`OC_ROOM_LOADS`), and the pool is 32 connections (`OC_DB_MAX_CONNECTIONS`; RLB-01b).
- MySQL/MariaDB: a server killed in the middle of a migration never started again ("migration
  N is partially applied"); the next start now finishes the migration (RLB-01).
- A date or recurring automation skipped its run when the canvas was opened after the slot's
  time and before the next sweep (the room moved the due slot to the next day; RLB-04).
- Memory stayed resident after rooms closed (alloc_release, PERF-11): the grouped snapshot writer
  committed up to 8 MB per transaction (now 1 MB), and save builds left their freed blocks in
  idle blocking threads' caches (now flushed).

- The editor's files are now served gzip-compressed to browsers that accept it: the build writes
  a `.gz` next to each text asset and the server sends it. The initial JS went over the wire as
  955 KB instead of its 294 KB gzip budget (BENCH-03).
- Load generator: a client refused by a full room retried every 0.5 s and counted as a drop;
  it now backs off and is counted as refused.
- Automation in a cluster (AUTO-CL): rule operations (API, editor, MCP) sent to a node that does
  not hold the canvas answered 503; they now run on the owner. A scheduled rule whose canvas was
  open on another node could be put off for five minutes at a time; the node holding the canvas
  now runs it. A run cut off by a node that stopped is logged as failed (`INTERRUPTED`) after an
  hour instead of staying "running".
- Nextcloud app: unified search hits no longer end in ".ocanvas" (NC-03).

### Tests

- `tests/automation_cluster.rs`: three nodes on Redis and MySQL/MariaDB (schedule once, also
  when a node dies; row changes once; loop guard, daily limit and auto-pause cluster-wide; no
  duplicate runs). CI job `automation-cluster` (MySQL 8.4, MariaDB 10.11).
- Offline (OFF-08): a canvas kept offline whose copy had expired lost its unsent changes on
  reconnect. The locked copy was never read into the document, so the replay sent nothing and
  then dropped the changes as sent. It is now read before anything is sent or held.
- Offline (OFF-08): a canvas locked by expiry while open kept its content in the page, hidden.
  The locked view (5c) now renders the title only, and drops the "You can view this canvas"
  banner while locked or paused.
- Offline merge summary (OFF-08): text you edited offline in a block someone else moved was lost
  without a word, because a move deletes the block and inserts a copy with the same id. The
  summary now compares blocks by their Yjs item, offers the text back ("You edited a block that
  was moved"), and no longer counts deleting a block as editing it.
- Offline uploads (OFF-08): an image added offline shows the prototype's caption, "Waiting to
  upload · size · kept on this device" (others see "Uploading from the device it was added on").

### Added

- Browser benchmark (BENCH-03): `e2e/perf/first-screen.bench.ts` measures first screen, heap
  after GC, DOM size, script bytes and long frames on the S, M, L and 50 MB fixtures through the
  real server (Chromium, 4× CPU throttle, 40 Mbit/s, 40 ms RTT); budgets per fixture in
  `bench/budgets.toml`, checked nightly by `scripts/bench/check-browser.mjs`.
- `OC_MAX_PEERS`: the room cap per server, default 550, at most 1,000 (R1K; PERF-11). Profile of
  the X10K latency miss in docs/36 §4.1.
- Benchmark program, first part (BENCH-01, BENCH-04, ADR-079): `scripts/bench/run <scenario>`
  with scenario files in `bench/scenarios/` that state their load mix (X10K, R1K, STORM, SOAK, and
  the docs/22 scenarios run unchanged), `oc-bench scenario` (idle, presence-only and typing peers,
  latency per bucket, `kill -9` and restart mid-run with reconnect timing, source addresses),
  JSON results with hardware, load average and mix in `bench/results/`, seeded fixtures
  (`oc-bench fixture s|m|l|50mb`), `bench/budgets.toml`, the initial-JS and `--forbid` gate in
  `scripts/prepush.sh` and CI, and a nightly benchmark workflow.
- OFF-08 tests: a three-client simulated day offline in vitest (text, database cells, board
  objects, block deletes and moves, comments; the real replay frames, cut connections, the
  pending log and the merge summary; seeds 1, 7, 42 and `OC_FUZZ_SEED`, a long run behind
  `OC_FUZZ_LONG=1`), and Playwright `zf-offline-2` (expiry by the browser clock, queued upload end
  to end, the 5 MB pause).
- `integrations/nextcloud/test/e2e.sh`: a real Nextcloud 31 in Docker with the app, driven
  through Files, sharing, unified search and delete (NC-03); CI job `nextcloud-e2e`, nightly and
  on demand.

## [0.3.0] - 2026-11-26

Release and upgrade notes: [docs/35](docs/35-RELEASE-v0.3.0.md). Every new feature is off until the host turns it on.

### Added

- The automations panel (AUTO-06): "Automations" in the canvas menu, when the host turns
  automation on. Rules read as sentences ("When Status changes to Done in Backlog, then move the
  row to Archive"), switch on and off in place, and say when they ran or run next. Suggestions
  built from the canvas, a rule editor with a grouped trigger picker, conditions, up to five
  actions and a test run that changes nothing, and a run history with failed and stopped
  filters. Paused rules say why and offer "Run it as me". Viewers see the rules read-only. On
  phones the panel is a full-screen page.
- Find and replace in a canvas (SRCH-01, ADR-066, [approved prototype](docs/prototypes/v03-approved/search.html)):
  ⌘F opens a find bar over text, databases and boards; case, whole word and regular expressions
  (50 ms budget); Replace all is one undo step; view-only people can find but not replace. Matches
  inside live blocks are found (in the block's own text when it is connected) and labelled;
  Replace all changes this canvas, then asks separately "Replace in “<live block>” too?" for each
  live block you can edit, and applies it in that block's own room as one undo step (SRCH-06).
  View-only live blocks are never changed.
- Search all canvases (SRCH-04): results from the host's own search (`GET /search` callback),
  grouped by canvas, with deep links to the block; hidden when the host has no search callback.
- Automation, server side (AUTO-01..05, AUTO-07, ADR-067, ADR-068; off unless
  `[host.automation]`): rules stored in the canvas (`automations` root) run by the server as
  "Automation" on behalf of their owner, re-checked with the host's `/access` at every run.
  Triggers: row added, field changed, checklist item checked, comment or mention added, a date
  reached and schedules (every 15 minutes or more, in the canvas time zone, even with the canvas
  closed). Actions: set a field, move a row, check or add checklist items, comment, notify through
  the host's `POST /mentions`, and call a URL signed like webhooks on allowed origins only. Loop
  guard (never itself, 3 deep), limits, auto-pause after 10 failures, a metadata-only run log
  (30 days), `automation.ran`/`automation.failed` events, `perms.automate`, migration 0010, the
  API (`/api/v1/files/{id}/automations…`) and MCP tools.
- Offline copies, server side (OFF-01, OFF-07, ADR-063/064): `[host.offline]` (off by default;
  checked at start-up; JWT hosts only), the launch token's `perms.offline` and `offlineReason`,
  an ES256 offline grant in the session answer that the editor keeps with its copy and uses only on
  the device, a revocation generation per host and person (migration 0011; Redis `oc:offgen:`)
  raised by `POST /api/v1/offline/revoke`, and the `GET /v1/offline/clear` sign-out page. The server
  stores one number per host and person, never content.
- Offline-first editing in the editor (OFF-02..07, ADR-063/064/073, the approved prototype): a person
  keeps a canvas on their device ("Available offline on this device"), encrypted in IndexedDB under a
  per-person device key; it opens and edits without a network (a service worker caches the editor
  code, never content) and locks when its 7-day grant runs out. The save pill shows where changes are
  (on this device, or this tab only). Reconnecting is a fresh launch through the host; unsent changes
  go in frames under the frame and rate limits, long sessions get a "Before <name>'s offline changes"
  version first and collaborators a toast. A merge summary appears only for edits inside a deleted
  block (restore as a new block) and both-sides cell changes (use mine). View only on reconnect holds
  the changes (download or discard); no access deletes the copy. Images added offline wait as
  `oc-pending:` and upload first. Hosts clear the device at sign-out with `OpenCanvas.clearOffline()`
  or the `/v1/offline/clear` iframe and list copies with `OpenCanvas.offlineFiles()`.

- Live blocks in the editor (LIVE-03, LIVE-07, [approved prototype](docs/prototypes/v03-approved/live-blocks.html),
  ADR-073): an always-visible header (Live mark, title, the people in it, Open source, options),
  editing in place with presence, a one-time hint on the first
  edit, view only, and every failure state (connecting, not up to date, no access with or without
  the title, deleted or moved, access removed, limits). The header says where the source lives
  ("from Leadership weekly › Q1") when the host's `/access` answers the new optional `path` (≤ 200
  characters, shown as text), else the host's name. Inside a live block, "/" offers the same
  categorised insert menu, filtered by the host profile, without live blocks (depth rule) and
  without what acts on the embedding canvas (assistant, import, uploads, SDK blocks). "Make live…" in the block menu, "Live
  block" in the insert menu through the host's own picker (`UI_PickLiveBlock` →
  `Action_InsertLiveBlock`), and paste a block link as a live block, a reference or a link.
  References refresh on their own and flash once. "Convert to a copy" and "Who can see this"
  (`GET /v1/live/audience`). A host answers `/access` with 410 for a deleted live file. Phones get
  a compact header and an options sheet. The live block code loads only when a canvas shows one.

- `<open-canvas view="block">` (LIVE-06): one live block with compact chrome for chats and side
  panels; its height follows the content (`UI_Resize`, `oc:resize`). The SDK gains
  `insertLiveBlock()`, `livePicker()`, `liveBlockUsage()` and the `oc:pick-live-block`,
  `oc:live-block-open` and `oc:live-block-usage` events.

- Search across canvases, server side (SRCH-02/03/05, ADR-065): every saved `.ocanvas` carries
  `search.json`, a plain-text projection with block ids and heading trails for the host to index
  (comments only with `[host.search] comments = true`; never in-file history; at most 2 MB).
  `POST /api/v1/extract` answers it statelessly for a `.ocanvas` or Markdown body. Hosts may
  implement `GET /search` (`[host.search] callback = true`); `GET /api/v1/search` and the MCP tool
  `canvas_search` proxy it for user tokens only, 10 a minute per user, dropping files the host's
  `/access` refuses. OpenCanvas keeps no index and caches no result. The sample host indexes
  `search.json` and serves the callback and a search page.

- Nextcloud app (SRCH-05): canvases appear in Nextcloud's unified search. Every write of an
  `.ocanvas` indexes its `search.json` into the app's `oc_opencanvas_search` table (Nextcloud's
  index, not OpenCanvas's), results are only files the person can open in Nextcloud, and each one
  opens the canvas at the matching block. `occ opencanvas:search-index` indexes existing files.

- Portable live blocks, server side (v0.3, behind `[host.flags] live_blocks`, off by default):
  the host contract (LIVE-01, docs/05 §2c, ADR-070): `[host.live]` checked at start-up, the
  `POST /files` callback, `/access` required (with optional `name` and `callbackToken`), the
  token's `perms.live` and `live` claims, derived sessions for embedded live files
  (`POST /v1/live/session`) and "Make live" (`POST /v1/live/make`).

- Live block rooms (LIVE-02, docs/15 §3 and §4.4, ADR-071): the `liveBlock` and `blockRef` nodes in
  the editor schema (no node view yet), `caps=live` and the 4426 guard so a 0.2 editor deletes no
  live block, the depth rule, at most 50 references, the snapshot policy and `perms.live` on every
  write path, at most 8 live rooms per session, presence `from` and the `live.embedded` /
  `live.removed` events (ADR-069).

- Live block projections, snapshots, exports and render (LIVE-04/05/06, ADR-072): `GET
  /v1/live/projection` with ETags, `POST /v1/live/refresh` under the snapshot policy, exports that
  inline only what the exporting person can read, and API operations `makeLive`, `listReferences`
  and `renderFile` (`GET /api/v1/files/{id}/render`) in the OpenAPI document, both clients and the
  conformance suite.

### Changed

- Trademarks (LEGAL-01): the Nextcloud and Mattermost docs pages, the Nextcloud app's description
  and planned App Store text, and NOTICE now say that Nextcloud and Mattermost are trademarks of
  their owners and that OpenCanvas is not affiliated with or endorsed by either. The Mattermost
  plugin's text uses "Mattermost" only as an adjective ("Files are stored on your Mattermost
  server", "open it in the Mattermost web or desktop app", "Sign in to your Mattermost account
  first"). The approved Nextcloud prototype no longer draws the Nextcloud logo.

## [0.2.1] - 2026-11-26

### Added

- The categorised insert menu (INS-01, [approved prototype](docs/prototypes/insert-menu-approved/)):
  "/" opens Quick insert, Recent, goal chips and five categories (Content, Data & planning,
  Visual & diagrams, Layout, Extensions) with flyouts on desktop and drill-in on phones.
  Heading, List, Callout and Columns pick their variant inline (Tab); Database and Diagram have
  a second step with previews (Board, Calendar and Gallery views; Flowchart, UML, ERD, network,
  mind map, org chart, wireframe). `/h2`, `/todo`, `/board`, `/kanban`, `/uml` and the old ids
  land on the variant; intent search ("track tasks", "plan a sprint") shows why each result
  fits; no results offers "Did you mean". Recent stays in the browser. The gallery takes the same
  categories with variant chips. `[host.editor] intents` and `chips` turn off or replace the
  goal chips (docs/05 §2b). Profiles with 8 or fewer blocks get a flat list.

### Fixed

- Gallery: Enter inserts the focused card, not the first one.
- A newly inserted SDK block takes focus when its frame is ready only while it is still selected.
- "Browse all blocks" shows only in the full workspace profile.

## [0.2.0] - 2026-11-25

- The headless API (`/api/v1`) is on by default; `[host.flags] api_v1 = false` turns it off per host.

The release notes and the scope lock are in [docs/32](docs/32-RELEASE-v0.2.0.md); read the
upgrade notes in it first. The block SDK runtime (BSDK-03/04), host editor profiles (EDP-01) and
block discovery metadata land before the tag.

### Added

- Editor profiles (`[host.editor]`, docs/05 §2b): `notebook`, `meeting`, `project`,
  `diagramming`, `document` or `full` (default), or an explicit list of stable block ids
  (`core.*`), decide which blocks the / menu, "+" and phone insert sheets, Turn into and markdown
  shortcuts offer; intent keywords ("track tasks", "draw architecture", "schedule") find blocks.
  `[host.editor.features]` switches comments, version history, AI, diagramming, templates and
  import, enforced on the server where they have routes, and win over the older `[host.flags]`.
  Profiles only hide: every existing block still opens and edits. The session carries `editor`.
  The Jitsi sample uses `meeting`, the Matrix sample `notebook`.

- **Headless API is the supported contract.** `/api/v1` with OpenAPI 3.1, RFC 9457 errors,
  scoped user tokens shared with MCP, `Idempotency-Key`, signed cursors, rate limits, the events
  stream and the sync token. Most of it shipped in 0.1.2 behind `[host.flags] api_v1`.
- **Webhooks** for the events-stream events (WH-01): `[host.webhooks]`, signed deliveries
  (`X-OpenCanvas-Signature` v2, `Idempotency-Key` = event id) from a durable outbox (migration
  `0009_webhook_outbox`), retries with backoff, each sent once per cluster, same origin as
  `callback_base` only.
- **Clients:** TypeScript `@opencanvas/client` and Rust `opencanvas-client`, generated from the
  OpenAPI document, with retries, idempotency keys, paging, events resume and webhook
  verification. They share a conformance suite (HAPI-06, HAPI-07).
- MCP canvas tools are adapters over the API operations, with one scope check, limiter and
  idempotency store, and a parity contract test (HAPI-08). New operation: `POST /api/v1/files/{id}/boards`.
- **Block SDK (data side):**
  - `block.json` manifests installed by the operator (`OC_BLOCKS_DIR`, sha384 integrity,
    `OC_BLOCKS_ORIGIN`) and enabled per host with `[host.blocks]`;
  - JSON Schema validation of attrs and data on every write path;
  - one generic `extBlock` node and an `ext` root;
  - declarative export templates and fallbacks;
  - data versions with declarative migrations (BSDK-01, -02, -05).
- API reference on the website (`/api/`): guides for authentication, errors, pagination,
  idempotency, rate limits, events, webhooks and the SDKs, and one page per resource generated
  from the OpenAPI document, with samples in curl, TypeScript, Rust and Python.
- `tools/check-openapi.py`: every API operation is documented with examples and its error codes.
- Acceptance rows for v0.2 in docs/23, and the v0.2 security audit in docs/18 §6.

### Changed

- The 0.1 host routes (`/v1/files/{id}/patch|commit|role|import|session`, `/v1/convert`) answer
  with `Deprecation` and `Link: rel="successor-version"`. They are removed in v0.3.
- An editor older than 0.2 that would delete an SDK block is closed with 4426 ("editor out of
  date: reopen the canvas").
- Nodes that start together on an empty database wait for each other's migrations, instead of
  one failing (SEC-47).
- A webhook sweep claims at most 40 deliveries, and the next sweep starts at once (SEC-48).

### Security

- SEC-46: room updates over the WebSocket are checked against installed SDK block schemas, as API
  and MCP writes are. A broken block could otherwise make the file unopenable.
- SEC-49: draw.io and Excalidraw label cleaning is linear; it was quadratic on raw-text tags.
- SEC-50: icon SVGs are counted with `<use>` references expanded, and refused past 2,000 drawn
  elements.
- SEC-51: a restore's undo cannot be reached with a crafted `restoreId` by a user whose id is a
  suffix of the restorer's.
- SEC-52: `opencanvas_client::verify_webhook` no longer overflows on an extreme header timestamp.
- SEC-53: a host that answers 404 to the version-list call is asked again after 5 minutes.

## [0.1.2] - 2026-11-24

See the [release and upgrade notes](docs/31-RELEASE-v0.1.2.md).

### Added

- Nextcloud WOPI app, Mattermost channel canvases, and Element / Matrix room widgets.
- Diagram mode with searchable shape libraries, ports, obstacle-aware connectors, auto-layout,
  draw.io and Excalidraw import, and draw.io and Mermaid export.
- Version history with named versions, preview and comparison, restore and temporary undo
  where supported by the host.
- Headless API under `/api/v1` with OpenAPI 3.1, scoped tokens, and idempotency keys on file writes.
- API events stream (SSE and WebSocket) with resume, and a headless sync token.
- Server-rendered previews, host team templates, and a Grafana dashboard with alert rules.

### Changed

- Large boards use incremental projection and draw less detail when zoomed out.
- Editor controls and icons scale with the reader's text size.
- Hosts can set per-host frame ancestors and temporary-canvas wording.

### Fixed

- Concurrent edits preserve separate diagram properties during mixed-version collaboration.
- A Jitsi role change takes precedence over launch tokens issued before the change.

## [0.1.1] - 2026-11-23

Jitsi Meet integration and temporary canvases. No upgrade steps: existing hosts behave as before.

### Added

- **Jitsi Meet** (`integrations/jitsi/`, JIT-02): `mod_opencanvas.lua` gives every meeting a
  shared canvas in Jitsi's Shared document slot, like Etherpad. One Prosody plugin plus `.env`
  lines, no Docker image or compose changes. Per-person launch tokens, a fresh token on reload,
  the meeting end closes the canvas. Tested end to end against a stock docker-jitsi-meet
  (stable-11509-1) with two browsers; guide in `integrations/jitsi/README.md`.
- **Temporary canvases** (`storage = "ephemeral"`, ADR-043, JIT-01) for hosts with no file
  storage: no load or save callbacks; everything is deleted when the room closes (idle grace or
  `DELETE /v1/files/{id}/session`). A server restart or deploy keeps the canvas for the reconnect.
- `template` for temporary canvases: a built-in template id (`meeting`, `standup`, `retro`, …)
  or an `.ocanvas`/Markdown file, applied once by the server. Unset: blank.
- Editor: a temporary canvas says "Not saved · temporary", opens without the template picker,
  shows no host name, and its ended screen says it was deleted.

### Fixed

- The block handle (+ and drag grip) disappeared when the pointer crossed the gap between the
  text and the handle, so it could not be clicked or dragged.
- Plugin: tokens signed with Jitsi's `luajwtjitsi` did not verify (non-standard signature
  encoding); the plugin now signs with Prosody's own HMAC. Jitsi appends its Etherpad options
  with `?`, which broke the token; the launch URL now ends in `&ep=`.

### Changed

- The template button in the top bar of an open canvas is gone; new canvases still start from
  the template picker (or blank, for a temporary canvas).

## [0.1.0] - 2026-11-23

The first final release: v0.1.0-alpha.1 plus the alpha.2
security fixes and the three release blockers (scope: [docs/26](docs/26-RELEASE-v0.1.0-SCOPE.md)).
Support is best effort with no SLA. Release notes, upgrade notes and known limitations:
[docs/28](docs/28-RELEASE-v0.1.0.md).

### Upgrade notes

- **WOPI hosts require proof keys.** With any WOPI host configured, the server refuses to start
  without `OC_WOPI_PROOF_KEY` (PEM, or sealed with `opencanvas seal-proof-key`); on Helm set
  `wopi.proofKeySecret`. Rotate with `OC_WOPI_PROOF_KEY_OLD` (Helm `wopi.oldKey: true`).
- **MCP needs `OC_PUBLIC_URL`** or `[host.ai] mcp_audience`; without either, MCP answers `404`.
- **MCP tokens must name their files** (`files` claim) unless the host has the `/access`
  callback or sets `[host.ai] mcp_all_files = true`.
- **WOPI sessions are capped at 10 h** after the launch.
- **Invalid documents and writes are refused:** an `.ocanvas` that breaks the block schema is
  refused when read (`/v1/convert`: 400 `INPUT_INVALID`), and a REST patch, import or MCP write
  that breaks it answers 400 `PATCH_INVALID`. Unknown blocks and attributes are still kept.

### Added

- **WOPI proof keys (WOPI-13):** every WOPI call is signed (`X-WOPI-TimeStamp`, `X-WOPI-Proof`,
  `X-WOPI-ProofOld`, SHA256withRSA); `/hosting/discovery` publishes the current and old keys;
  `opencanvas seal-proof-key`; the reference WOPI host verifies proofs; Helm
  `wopi.proofKeySecret`.
- **Block schema validation (MOD-01)** in `oc-model` on `.ocanvas` read, REST patch, import and
  MCP writes, with JSON-pointer paths; unknown nodes are warnings, kept and counted in
  `oc_schema_warnings_total`.
- **Template load test (FC-07):** all 40 built-in templates validate and round-trip through
  `.ocanvas`.
- **Release artefacts:** `.github/workflows/release.yml` builds a multi-architecture image
  `ghcr.io/casualoffice/opencanvas` (linux/amd64, linux/arm64) pinned to the tag, standalone
  Linux binaries (x86_64, aarch64) with the editor bundle, checksums and build provenance.
- The v0.2 plan ([docs/27](docs/27-ROADMAP-v0.2.md)) and the release roadmap (ADR-038).

### Changed

- Licence: the Apache License 2.0 (ADR-037), with NOTICE and SPDX headers.

### Fixed

- Memory was not returned after idle rooms closed (jemalloc purge refused and the error
  ignored): RSS with 0 rooms after eviction fell from 856 MB to 174 MB (docs/22 §9.7).

### Security

- **MCP audience (SEC-33):** the MCP token audience comes from `[host.ai] mcp_audience` or
  `OC_PUBLIC_URL`, never from the request's `Host` header. Without either, MCP is off (`404`) and
  the server logs one start-up warning.
- **MCP file scope (SEC-34):** when the host has no `/access` callback, an MCP token must name
  its files in a `files` claim; a token without one is refused (`FILES_REQUIRED`). The broad
  behaviour (one token's role on every file) needs `[host.ai] mcp_all_files = true`.
- **WOPI session cap (SEC-35):** a WOPI session ends at `access_token_ttl` or 10 h after the
  launch, whichever is first, like a JWT session.
- **WOPI caller authenticity (SEC-44):** WOPI hosts can verify that calls come from OpenCanvas
  (proof keys, above). Signing uses `rsa` 0.10.

## [0.1.0-alpha.1] - 2026-11-23

**Licence:** relicensed from BUSL-1.1 to the Apache License 2.0 before this first release, with
attribution through NOTICE and an SPDX header in every source file (ADR-036).

Embeddable collaborative workspace canvas. The first alpha, for evaluation; there is no production
SLA. Release notes, known limitations, backup and recovery:
[docs/25](docs/25-RELEASE-v0.1.0-alpha.1.md).

### Added

- **Editor:** rich text blocks (headings, lists, checklists, toggles, quotes, callouts, code with
  syntax highlighting, simple tables, images, files, link cards, sandboxed embeds, columns), slash
  menu, block menu, selection toolbar, and side-panel and phone layouts.
- **Databases:** typed fields; table, board, calendar and gallery views; filter, sort and search;
  row detail; spreadsheet keyboard, ranges and clipboard; CSV import and export.
- **Whiteboards:** pen, sticky notes, shapes, text, bound and elbow connectors with waypoints,
  frames, images, multi-select, groups, alignment, snapping, minimap, SVG and PNG export.
- **Templates:** 40 templates in 9 categories, plus blank canvas, database, whiteboard and import.
- **Collaboration:** live co-editing over Yjs, cursors, avatars, follow mode, comments with
  mentions, a shared undo stack, and view, comment and edit roles enforced on the server.
- **Host integration:** HS256, RS256, EdDSA and JWKS launch tokens; signed callbacks; the live
  role API; host members and revocation; the `<open-canvas>` embed SDK and postMessage API;
  access expiry warning and quiet renewal (ADR-036).
- **WOPI client mode:** discovery, CheckFileInfo, GetFile, PutFile, PUT_RELATIVE conflict copies,
  assets and mentions, and a reference WOPI host.
- **Saving:** autosave only, through a durable outbox; host 409 conflicts save a copy or reload.
- **Import and export:** `.ocanvas`, Markdown, HTML, CSV, DOCX, PDF (Gotenberg sidecar, with a
  print fallback) and board SVG/PNG; server-side Markdown, HTML and CSV import, off by default.
- **Storage and deployment:** SQLite by default; MySQL 8.4 and MariaDB 11.4 with `DATABASE_URL`;
  cluster mode with Redis leases and relay, and a Redis-only cluster (ADR-030); Docker image and
  Helm chart.
- **Durability:** `memory` mode by default without Redis (ADR-029), `wal` mode with batched WAL
  and group commit, and a hot WAL in Redis (ADR-028); fencing epochs against stale room owners.
- **AI assistant and MCP endpoint (experimental, disabled by default):** server-side model
  providers (Claude Platform, OpenAI-compatible servers), plan → approve → act → review → undo
  runs, suggestions, limits, quotas and audit; MCP at `POST /mcp/{hostId}` with host-issued
  tokens (ADR-031 to ADR-035).
- **Operations:** `/healthz`, `/readyz`, Prometheus `/metrics` including `oc_wal_append_seconds`,
  graceful drain with HTTP 503 for new WebSocket upgrades, `scripts/bench.sh` capacity and chaos
  benchmarks, and `scripts/audit.sh` supply-chain checks.
- Documentation: PRD, architecture, technical design, integration guide, build contract,
  security and limits, capacity and sizing (docs/22), acceptance matrix (docs/23), and AI and MCP
  (docs/24); the public website.

### Changed

- jemalloc is the default allocator; memory is purged when a room closes (docs/22 §9.6, §9.7).
- Idle rooms are saved and dropped after `OC_ROOM_IDLE_MS` (60 s).
- Outbound updates are merged into one frame per room every 40 ms; socket write batches are capped.

### Fixed

- A `.ocanvas` file whose `ydoc.bin` is a v2 Yjs update loaded as an empty canvas (docs/23 FC-03b).
- Saves kept using a revoked editor's token after a role change (docs/23 PERM-05).
- A frozen node could keep writing rooms another node had claimed; a failed WAL append was still
  fanned out; MariaDB deadlocks were not retried; a draining node accepted and then closed
  WebSocket upgrades (docs/22 §8 weaknesses 3, 4, 5, 7).
- The host's `export_formats` flag was not enforced (docs/23 EX-09).
- Memory was not returned after idle rooms closed: the jemalloc purge call was refused and the
  error ignored; RSS with 0 rooms fell from 856 MB to 174 MB in the S2 run (docs/22 §9.7).

### Security

- Callback and outbox tokens sealed at rest with AES-256-GCM under `OC_KEK`; the server refuses
  to start without `OC_KEK` outside development.
- HTML export is sanitised and served with a sandbox CSP; imported HTML drops scripts, event
  handlers and `javascript:` links.

[Unreleased]: https://github.com/CasualOffice/opencanvas/compare/v0.4.6...HEAD
[0.4.6]: https://github.com/CasualOffice/opencanvas/compare/v0.4.5...v0.4.6
[0.4.5]: https://github.com/CasualOffice/opencanvas/compare/v0.4.4...v0.4.5
[0.4.4]: https://github.com/CasualOffice/opencanvas/compare/v0.4.3...v0.4.4
[0.4.3]: https://github.com/CasualOffice/opencanvas/compare/v0.4.2...v0.4.3
[0.4.2]: https://github.com/CasualOffice/opencanvas/compare/v0.4.1...v0.4.2
[0.4.1]: https://github.com/CasualOffice/opencanvas/compare/v0.4.0...v0.4.1
[0.4.0]: https://github.com/CasualOffice/opencanvas/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/CasualOffice/opencanvas/compare/v0.2.1...v0.3.0
[0.2.1]: https://github.com/CasualOffice/opencanvas/compare/v0.2.0...v0.2.1
[0.2.0]: https://github.com/CasualOffice/opencanvas/compare/v0.1.2...v0.2.0
[0.1.2]: https://github.com/CasualOffice/opencanvas/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/CasualOffice/opencanvas/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/CasualOffice/opencanvas/compare/v0.1.0-alpha.1...v0.1.0
[0.1.0-alpha.1]: https://github.com/CasualOffice/opencanvas/releases/tag/v0.1.0-alpha.1
