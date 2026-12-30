# 45 — Agent pages: your AI and agent users on a live page

**Status:** Approved by the owner 2026-12-29, with every recommendation in §10. ADRs 087–091 (Accepted) in
[08](08-ADR-REGISTER.md); rows AP-01..AP-21 in [10](10-EXECUTION-TRACKER.md); prototype
`docs/prototypes/agent-pages/agent-pages.html` (approved, ADR-011).
Builds on [24](24-AI-AND-MCP.md) and does not replace it.

## 1. Outcome

A person asks Claude, ChatGPT, an IDE agent or their own agent for something. Instead of a wall of
chat text, the agent **opens a page in OpenCanvas and writes the answer there**. The person has the
link within seconds, sees the outline, watches each section arrive, edits alongside, comments on a
sentence, and the agent answers in that thread. The page stays: shared, versioned and owned by the
host like any other canvas.

**There are two different ways to get there** (owner clarification, 2026-12-29):

| | **A. Your AI, as you** | **B. An agent as its own user** |
|---|---|---|
| Example | You connect Claude; it helps you write | You ask "Report Agent" for a report; it makes the canvas and shares it with you |
| Who acts | You, through an app | The agent, under its own name |
| Whose page | Yours, in My canvases | The agent's; it shares it with you |
| What it can open | What you can open | Only what was shared with it, further limited to what the asker can open (§5A.4) |
| Shown as | "Claude · for Asha" | "Report Agent", like any other user |
| New UI | Yes (§4.6) | **None** (owner, 2026-12-29) |
| How it signs in | You approve it (OAuth) | A key an admin issues |
| Is it listening? | Only while your chat is open | Yes, so you can mention it, comment and assign it work |

Both share the same tools, live page, review, undo and safety (§4). They differ in identity,
connecting (§5 for A, §5A for B) and who the page belongs to.

Not in scope: hosting a model (docs/44), and an agent that acts outside the canvas.

## 2. Where we are (tested 2026-12-29 on `86ecb33e`)

The base is strong: 13 canvas tools, plus search, links and automation when enabled, over one
permission layer; real Yjs transactions; `ifMatch`; idempotency; cluster forwarding. It was built
for *editing an existing file*. It does not yet support *writing an answer on a page*.

| # | Finding | How it was checked | Effect |
|---|---|---|---|
| F1 | **Accepting a suggestion can do nothing and say it worked.** `acceptSuggestion` applies only `editText`; `replace`, `delete`, `insertAfter` and `append` are skipped, then marked `accepted` | Ran the real function for all four ops: returns `true`, status `accepted`, text unchanged | Silent loss of the change (AGENTS rule 7). `replace` is what MCP agents send most |
| F2 | **MCP suggestions are invisible when only MCP is on.** The review UI loads only with `ai.enabled`; its review bar counts only the viewer's own run | Ran `aiAvailability` with `{enabled:false, mcp:true}`: off. Read `Assistant.tsx:136` | An agent's change waits for a review nobody can see |
| F3 | **No MCP presence, no undo.** Only `ai:` and `automation:` origins are tracked | Joined a room as a second person during an MCP write: 0 awareness messages. `docs/24` §6.1 promises both | People see text appear from nowhere and cannot revert the run |
| F4 | **An agent cannot create a page.** No tool; host `POST /files` requires `parentFileId` | `tools/list`; `callbacks.rs` `CreateQ` | The core flow is impossible |
| F5 | **Workspace users cannot connect an agent.** The generated host entry has no `[host.ai]`; nothing issues MCP tokens | `engine.rs` `host_toml`; no OAuth code in `oc-workspace` | Our own product has no MCP |
| F6 | **An agent's own text becomes a suggestion.** Replacing a block the same client added a moment earlier returns `mode: suggest`, even with `mode: "direct"` | Live call | An agent cannot revise its own draft |
| F7 | **Markdown loses structure.** `> [!NOTE]` becomes a plain quote and `<details>` literal text, though callout and toggle blocks exist | Live call, block types read back | Agent pages look flat |
| F8 | **Reads do not tie text to ids.** Markdown in one field, a list of ids in another | Live call | Agents must guess which id is which paragraph |
| F9 | **Little guidance.** `ops` is documented as "array of object"; there is no syntax guide | `tools/list` | More failed calls |
| F10 | **Spec gaps (2026-07-28).** No `resultType`, `ttlMs`, `cacheScope`; not-found is `-32002` | Live call | Strict clients may refuse us. Extends ML-02 |
| F11 | **Agent-written images load from any address.** The editor CSP has `img-src https: http:`; the inert-link and inert-image control in docs/24 T2 does not exist | Read from code; not exploited live | A hijacked agent can leak page text in an image URL |
| F12 | **`canvas:write:direct` is never enforced** (known, SEC-37) | docs/18 | The consent wording would be untrue |

## 3. What good looks like

Read from the live tool contract of Claude's own docs connector (2026-12-29), Notion's MCP
reference and the MCP specification.

| Pattern | Why it works | Us |
|---|---|---|
| **Page first, content after.** The first call creates title and outline, before research | The person has a link in seconds | Adopt |
| **One section per call**, over a visible placeholder saying what is coming | The plan is visible and fills in | Adopt, with a safer placeholder (§4.3) |
| **Guide on demand.** Short tool descriptions plus a `guide` tool | Good formatting without a huge tool list | Adopt, generated from our schema |
| **Read only what changed** since the last read | Cheap follow-ups; people's edits win | Adopt |
| **Stale-write guard** on whole blocks, none for quoted-text edits | Never overwrites a person | Have it (`ifMatch`) |
| **Comments drive the agent**, which replies in the thread | The page is the conversation | Adopt (§6) |
| **Search-and-replace edits** (Notion `update_content`) | Models are good at it | Have it (`editText`) |
| Interactive card in chat (MCP Apps) | Page preview beside the answer | Later (AP-16) |

Where we can go further: true multiplayer with the agent's caret, whole-run undo, per-change review,
databases and boards, self-hosting, and any MCP client.

**A limit to be honest about.** MCP delivers a tool call's arguments whole, so an external agent's
text cannot stream letter by letter. the text arrives section by section, and each browser types it out behind
the agent's named cursor (ADR-094, owner 2026-12-30). The document holds the whole text from the start.
When someone stands in a paragraph that is still being typed, the rest of it shows at once, so their words
never land inside the agent's sentence.
Only the built-in Assistant, whose model stream we hold, could write word by word.

## 4. Design

### 4.1 The flow

```
Person            Agent (Claude, …)              OpenCanvas                    Host
  │ "compare X, Y, Z" │                               │                           │
  │──────────────────▶│ canvas_create(title, outline) │  POST /files (signed)     │
  │                   │──────────────────────────────▶│──────────────────────────▶│
  │                   │◀── url, runId, section ids ───│◀── fileId, url ───────────│
  │◀── link ──────────│                               │                           │
  │ opens the page: headings, placeholders, "Claude" in the avatars               │
  │                   │ canvas_write(section 1) ─────▶│ one transaction, fan-out  │
  │ sees section 1    │ canvas_write(section 2) ─────▶│                           │
  │ edits a line, comments on another                 │ autosave ────────────────▶│
  │                   │ run_finish(summary) ─────────▶│ placeholders and caret go │
  │ "fix my comment"  │ canvas_changes(since) ───────▶│ changed blocks, threads   │
  │                   │ canvas_patch + comment_add ──▶│                           │
```

### 4.2 Tools

Seven new tools for both ways, plus `agent_inbox` and `canvas_share` for agent users (§5A.3); the existing ones keep their names and behaviour. Each maps to an `/api/v1`
operation, so the parity contract (HAPI-08) holds.

| Tool | Input | Answer |
|---|---|---|
| `canvas_create` | `title`, `outline: [{heading, intent}]`, `markdown?`, `parentFileId?` | `{fileId, url, runId, sections: [{sectionId, heading}], cursor}` |
| `canvas_write` | `fileId`, `sectionId` or `at: "end"`, `markdown`, `replace?`, `runId?` | `{blockIds, cursor, remaining: [sectionId]}` |
| `canvas_changes` | `fileId`, `since: cursor` | changed blocks as Markdown, removed ids, new comments, suggestion outcomes, `cursor`; or `since: "unavailable"` with a fresh outline |
| `canvas_guide` | `topic?` (`text`, `media`, `databases`, `spreadsheets`, `charts`, `boards`, `shapes`, `other`) | Syntax and worked examples; a test runs them |
| `comment_resolve` | `fileId`, `threadId`, `resolved` | `{threadId}`. An agent may resolve only threads it started, or when the person asks |
| `suggestion_list` | `fileId`, `status?` | The caller's suggestions and what became of them |
| `run_finish` | `fileId`, `runId`, `summary?` | `{changed: {blocks, rows, shapes}}` |

Changed: `canvas_read` gains `format: "annotated"`, where each block is preceded by
`<!-- block:<id> rev:<rev> -->`. `canvas_patch` publishes a full JSON Schema for its ops.
`comment_list` gains `since`. Every error says how to fix the call.

### 4.3 Runs and placeholders

A **run** is one agent working on one file. `canvas_create` or the first write starts it. A client
that sends no `runId` gets one run per (person, client, file), closed after 2 minutes without a
call. The handle is bound to host, person, client and file, and is never authentication (docs/24 T7).

- **Origin** becomes `mcp:<clientId>#<runId>`, tracked by the undo manager the Assistant uses.
- **Presence**: an awareness entry stamped by the server ("Claude · for Asha"), caret on the block
  last written. The name comes from the registered client, never from tool arguments.
- **Placeholders are presence, not content.** Headings from the outline are real blocks. The line
  under each ("Comparing prices from the three vendors…") lives only in the run's awareness entry.
  If the agent stops or crashes it disappears, a saved file never holds a stuck placeholder, and
  there is no new block type, so no compatibility guard for older editors.
- Runs live in memory with the room. If the node dies, the text stays and one-click undo is lost;
  version history remains.

**As built (2026-12-29).** The run is found from (person, client, file); tools take no `runId`. What
the agent owns is remembered as a fingerprint of each block it wrote, kept with the room's recovery
data, so it survives a restart. The empty line an open editor keeps at the end of a page is not
counted as anyone's text. The name shown is `[host.ai] name` when the operator set one, else the
registered client's. `cursor` in the answers waits for `canvas_changes` (AP-14).

### 4.4 Direct or suggested

The agent owns what it wrote until a person touches it.

| Target | Lands as |
|---|---|
| New content | Direct |
| A block this run wrote and nobody has changed since | Direct |
| Anything a person wrote or edited | Suggestion |
| The same, with `canvas:write:direct` granted **and** the host allowing it | Direct |

The second row needs no authorship store: the server remembers a fingerprint of each block after the
agent's write, and an equal fingerprint means untouched. When we downgrade a requested `direct`, the answer says so and why.

### 4.5 Canvas Markdown

One dialect, the same for import, `canvas_read`, export and the guide, with a round-trip test per
block. Standard syntax first, so models already know it.

| Block | Syntax |
|---|---|
| Callout | `> [!NOTE]`, `[!TIP]`, `[!WARNING]`, `[!IMPORTANT]`, `[!CAUTION]` |
| Toggle | `<details><summary>…</summary>` … `</details>` |
| Columns | fenced `canvas:columns 25,75`, columns divided by a line `+++ Optional title` |
| Every other block | fenced `canvas:<type>` with its attributes as one JSON object: `canvas:chart`, `canvas:database {"dbId": …}` |
| Anything Markdown cannot say (merged cells) | fenced `canvas:block` with the node as JSON |
| Underline, highlight, colour | `<u>…</u>`, `<mark>…</mark>`, `[text](canvas:color/red)` |
| Person, date | `[@Asha](canvas:user/u_1)`, `[Dec 4](canvas:date/2026-12-04)` |

Mermaid stays a code block for now, because the editor does not draw it. Unknown fences are kept
verbatim. Import of ordinary user Markdown gains callouts, toggles, nested lists, `<u>`, `<mark>` and
line breaks; the rest reads as before.

### 4.5a Everything a person can use, AI can use (ADR-092)

Owner, 2026-12-29: AI must be able to use every block and element, not a few. The rule: **a block
type may not ship unless AI can create it, read it, change it and delete it.** A test walks the
validator's list of node and mark types and fails for one that Canvas Markdown cannot carry there and
back, so a new block cannot be forgotten.

| Element | Create and change | Read |
|---|---|---|
| Text, headings, nested lists, checklists, quotes, code, tables, dividers, every text mark and colour | Canvas Markdown | `canvas_read` `format: "annotated"` |
| Callout, toggle, columns, image, link card, embed, file, chart, live block, block reference, extension blocks | Canvas Markdown (`canvas:` fences take the block's attributes as JSON) | the same |
| Mentions, dates, links to canvases | `[@Asha](canvas:user/u_1)`, `[Dec 4](canvas:date/2026-12-04)`, `[Plan](canvas:file/doc_1#b_2)` | the same |
| Database: name, all field types with formula, relation and rollup, rows, row notes, views, filters, sorts, grouping | `db_create`, `db_upsert_rows`, `db_add_field`, **`db_update`** | `db_describe`, `db_query` |
| Spreadsheet: cells, formulas, formats, sheets, rows and columns, freeze | **`sheet_write`** (makes the block when there is none) | **`sheet_read`** (values and formulas) |
| Whiteboard and diagrams: every shape, connector ends and routes, libraries, containers, order, draw.io and Excalidraw source | `board_add_shapes`, **`board_update`** | `board_read` (every key) |
| Images and files | **`asset_add`** (base64, stored by the host) | links in the page |
| Comments | `comment_add`, **`comment_resolve`** | `comment_list` |
| Page title, icon, tone | **`canvas_set`** | `canvas_read` |
| Automation rules | `canvas_automation_*` (already there; not for agent accounts) | `canvas_automations` |
| How to do any of it | **`canvas_guide`** `{topic}` | |

Rules for the new tools:

- **Attributes are not re-invented.** A `canvas:` fence and the JSON tools take the stored names of
  docs/15 §4. One checker (`validate`) judges them all.
- **A reference must exist.** A database, board or sheet id that is not in the file is refused, so AI
  cannot leave a broken block.
- **Deleting** a field, a sheet or a whole block's data, more than 50 rows or more than 20 shapes needs
  `confirm: true`. Undo all takes back the run's data changes as well as its text.
- Block text keeps the direct-or-suggested rule (§4.4). Data changes land directly, as
  `db_upsert_rows` always did; there is no suggestion view for cells and shapes.
- `canvas_read` `markdown` and file export stay as they are; `annotated` is the lossless form.

As built (2026-12-29): `oc_model::canvas_md` (reader and writer), `ai/tools/{data,sheet,guide}.rs`,
`guide.md`, `shape-kinds.json` (written by the board package's test). Tests: `canvas_md_tests.rs`
(every node and mark type of the validator, there and back), `tests/ai_elements.rs`,
`tests/agent_pages.rs`, `tests/mcp_api_parity.rs`. A chart takes its range in A1 and its fields by
name; the server stores ids. Sorting keeps a total below the range on the same cells. Not covered: a
person's reactions to a suggestion (`suggestion_list`, AP-14) and rules for agent accounts.

### 4.6 What people see

Prototype: `agent-pages.html`. It reuses the approved Assistant design (docs/prototypes/assistant-approved).

1. **Agent in the avatar row**, with the client's name, and Follow.
2. **Filling page**: placeholder under each empty heading; a pill "Claude is writing · 2 of 4" with
   **Stop**. Stop ends the run, and later calls get `RUN_STOPPED`.
3. **Run card** when done: what changed, **Keep**, **Undo all**.
4. **Review** for suggestions from any agent, grouped by run, with a real before and after for
   replace, insert and delete.
5. **Comment threads** in which the agent replies under its own name.
6. **Connect your AI** (Workspace settings): address to copy, steps per client, connected apps with
   last use, Disconnect. **Consent screen**: which app, as whom, what it may do.

States also covered: agent stopped, agent lost, read-only viewer, phone, dark.

## 5. Connecting your own AI (A)

### 5.1 Workspace: a token in the app's configuration (ADR-093)

Owner, 2026-12-29: connecting is "via configuration .. or so token". A person makes a personal token
(`ocp_…`) and puts it in their AI app's configuration as `Authorization: Bearer`. Built:
`oc-workspace/src/ai_tokens.rs`, `0005_ai_tokens`, `/me/ai-tokens`, `admin ai-token`, `WS_AI_TOKENS`.

- Stored as SHA-256, shown once, 1 to 365 days (90 by default), at most 10 a person, read only or read and
  write.
- Exchanged like an agent's key (§5A): the engine asks `POST /agents/token` and gets a 15-minute JWT for
  the person. The engine stays a resource server (ADR-032).
- Ends when removed, expired, or its person gets a new password, signs out everywhere else or is suspended.
- Made, listed and removed on the Workspace page You › AI apps (AP-12, `workspace/src/account.tsx`), by the
  API or on the command line.

### 5.1a Later, if needed: sign in with OAuth (ADR-088)

Not needed for apps that can send a header. Only apps whose connectors insist on a sign-in window need it.

ADR-032 stands: the OpenCanvas *engine* is only a resource server and the *host* issues tokens. The
Workspace is a host, so the Workspace becomes the authorization server for its own people.

- OAuth 2.1 code flow, PKCE S256 only; RFC 8414 metadata; RFC 9207 `iss`; RFC 8707 `resource`
  honoured and accepted when absent.
- Registration: Client ID Metadata Documents, plus dynamic registration, deprecated in the new spec
  but still the fallback Claude uses. Metadata fetches are SSRF-guarded.
- Redirects match exactly. Claude's hosted apps use `https://claude.ai/api/mcp/auth_callback`;
  Claude Code uses a loopback address, where the port is ignored.
- Access token: 15-minute JWT, audience `/mcp/{hostId}`. Refresh token: 60 days, rotated, stored
  hashed; reuse revokes the family. Sign-out-everywhere, disconnect and account removal revoke it.
- Consent is per app, with scopes in plain words. Scopes: `canvas:read`, `canvas:comment`,
  `canvas:write`, `canvas:create` (new), `canvas:write:direct` (off unless ticked).
- An admin can turn agent access off, or allow only listed apps.

A claude.ai connector needs a server reachable from the internet over HTTPS. Claude Code and other
local clients also work against a private address.

### 5.2 Other hosts

Nothing new is required; they mint tokens as today. To allow page creation they accept `POST /files`
without `parentFileId` (ADR-090) and return `url`. A host that answers `404`, `405` or `501` simply
has no `canvas_create` in its tool list.

### 5.3 Where new pages land

In the person's private **My canvases**, unless the agent names a parent the person can edit.
Creating is never sharing.

## 5A. Agents as users (B)

**No UI changes for B** (owner decision, 2026-12-29). An agent is an ordinary user in the screens
that exist: people list, sharing, share notification, mentions, comments, version authors. No badge,
no *Ask an agent* box, no Agents admin page; those prototype scenes are not built. Agent accounts are
managed with the Workspace command line and admin API.

### 5A.1 What an agent account is

A row in the Workspace's people with `kind = agent`: name, picture, description, and a
**responsible person** who answers for it. It works like a guest: it sees nothing until something is
shared with it, and can never be an admin or sign in to the web app. Because it has a normal user
id, sharing, roles, comments, mentions, version authors and the host's `/access` answer apply to it
unchanged. The engine's permission model does not change.

OpenCanvas gives the agent an identity and a place to work. **The agent's brain runs elsewhere**: a
Claude agent, the customer's own service, a scheduled job. The built-in Assistant can become an
agent account later.

### 5A.2 The flow

```
Asha                      OpenCanvas                         Report Agent (always on)
 │ "Q4 support report"        │                                      │
 │ (an @mention, or           │  request, asker = Asha               │
 │  the agent's own chat) ───▶│─────────────────────────────────────▶│
 │                            │◀─ canvas_create, share with Asha ────│
 │◀─ "Report Agent shared     │                                      │
 │    Q4 support report"      │◀─ canvas_write × n, run_finish ──────│
 │ opens it, watches or waits │                                      │
 │ comments "split by team"──▶│─ inbox ─────────────────────────────▶│
 │◀─ page changed, reply in thread, from Report Agent ───────────────│
```

### 5A.3 Asking and getting the page

- **Two places to ask:** `@Report Agent` in a page or comment, with the existing mention menu;
  or the agent's own chat, Slack or app, where it simply returns the link.
- **`agent_inbox`** `{since?, wait?}` returns requests, mentions, comments on its pages and tasks
  assigned to it. Polling works for an agent with no public address. The existing signed webhook
  tells an agent that has one.
- **`canvas_share`** `{fileId, people: [userId], role, message?}` gives access and notifies. The link
  opens because the person now has access, not because the link is public.
- The asker gets the page at the first call, so they can watch, and one notification when it is
  ready. No third message.
- **The asker gets Full access** to what they asked for: they can share, move or delete it. If an
  agent is removed, its remaining pages move to its responsible person. Nothing is orphaned.
- In shared pages it follows its role: Commenter may only comment and suggest; Editor writes new
  content directly and suggests changes to people's text (§4.4).

**As built (2026-12-29).** The inbox has mentions and shares from people. A comment on the agent's own
page reaches it only when it mentions the agent; tasks, `wait`, `message` and the webhook are not
built. The asker is told when the page is **made**, with the link, not again when it is done. An admin
setting for "only verified requests" is not built.

### 5A.4 Not a way around permissions

An agent many people use can see several people's files. Without a rule, Asha could ask it about a
page only Ravi may open.

- **Every request has an asker.** While working on it, reads are limited to what **both** the agent
  and the asker can open; search follows the same rule.
- Requests made in OpenCanvas carry an asker we verified. For requests from the agent's own chat,
  the agent names the asker. We apply the limit, but **cannot check the name**. The guide says
  so, and an admin may allow only verified requests.
- An agent shares with people inside the organisation who are allowed to use it. No public links and
  no outside invitations unless an admin turns that on.
- Agents do not answer other agents by default, so two of them cannot loop.

### 5A.5 Keys

- An admin creates the agent and copies its key once. Stored hashed; two keys may overlap for
  rotation; pausing or removing the agent cuts it off at once.
- The key is exchanged for the same 15-minute token (`client_credentials`), so the engine still
  accepts only short-lived JWTs. Many agent tools can only send one fixed header, so the MCP endpoint
  also accepts the key itself and asks the host to exchange it (signed callback, answer cached 60 s).
- claude.ai's own connectors do not support `client_credentials`; they are for A.

### 5A.6 Other hosts

A host that already has bots mints tokens with the bot's user id as `sub`. `canvas_share` needs an
optional callback, `POST /files/{id}/shares`; without it the tool is not listed.

## 6. Comments as the conversation

1. **Pull (AP-3, works with every client).** The person returns to the chat, or the agent keeps
   working; `canvas_changes` returns new comments and edits; the agent acts and replies in thread.
2. **Built-in Assistant.** Where a model is configured, `@Assistant` in a comment starts a run.
3. **Agent users (B).** They are always on: mentions and comments reach their inbox or webhook, and
   they answer as themselves.

For A, a comment cannot wake a chat that is closed; MCP has no way to do so. So the "@" menu offers
only agents that will actually hear it, and comments to your own AI say "Claude will see this when you
continue your chat".

## 7. Safety

Everything in docs/24 §9 applies. New or repaired:

| Risk | Control |
|---|---|
| Leak through an image or link (F11) | Agent-written images outside the host's origins render as a "Load image" chip until a person clicks. Enforced from a server-stamped `via` attribute, not by asking the agent |
| Instructions hidden in a page or comment | Content stays marked untrusted. Comments carry `author.isCaller`, so a client can tell the person's own request from someone else's text |
| An agent used to reach files the asker cannot open | Reads limited to agent ∩ asker (§5A.4) |
| Stolen agent key | Hashed, shown once, rotated, last use shown, pause cuts it off; the agent sees only what was shared with it |
| Page spam | 20 new pages an hour per person by default; `Idempotency-Key` honoured on create |
| Posing as someone | Name and badge come from the registered client; unverified apps are shown as such |
| Runaway edits | Stop; write limits; more than 5 deletes needs confirmation, asked through the spec's `input_required` where supported |
| Broad consent | Smallest scopes first; `canvas:write:direct` enforced (closes SEC-37) |

## 8. Delivery

Sizes compare rows with each other. Each phase ships alone; UI rows wait for the prototype.

| Row | Work | Size | Needs |
|---|---|---|---|
| **AP-0** | **Make today's promises true** | | |
| AP-01 | F1: accept applies every op, or refuses and stays pending; never a false `accepted` | S | – |
| AP-02 | F2: review UI for any agent's suggestions, with MCP alone | M | prototype |
| AP-03 | F11: agent-written images and links inert | M | – |
| AP-04 | F10, F12: spec 2026-07-28 results, headers, errors; enforce `write:direct` (takes over part of ML-02) | M | – |
| **AP-1** | **Write a page** | | |
| AP-05 | Runs: origin, presence, undo, Stop, idle close, cluster forwarding (F3) | L | – |
| AP-06 | `canvas_create`, host contract, sample host, Workspace (F4) | M | ADR-090 |
| AP-07 | `canvas_write`, `run_finish`, ownership rule (F6) | M | AP-05 |
| AP-08 | Canvas Markdown both ways (F7) | L | ADR-089 |
| AP-09 | Annotated reads, op schemas, `canvas_guide` generated from the schema (F8, F9, MCPS-01) | M | AP-08 |
| AP-10 | Editor: placeholders, agent avatar, pill, run card | M | prototype, AP-05 |
| **AP-2A** | **Your AI, as you** | | |
| AP-11 | Workspace authorization server, `[host.ai]` in its host entry (F5) | L | ADR-088 |
| AP-12 | Connect page, consent screen, connected apps, admin switch | M | prototype, AP-11 |
| AP-13 | Security review of AP-06, AP-11, AP-18 and AP-19 before each ships | M | AP-06 |
| **AP-2B** | **Agents as users** | | |
| AP-18 | Agent accounts, keys, token exchange, engine key callback, pause and removal | L | ADR-091 |
| AP-19 | `canvas_share`, asker on every request, agent ∩ asker reads, notifications that name the sender, page hand-over | L | AP-06, AP-18 |
| AP-15 | `agent_inbox`, webhook, mentions through the existing "@" menu, tasks assigned to an agent | M | AP-18 |
| AP-20 | Create, key, pause and remove agents from the command line and admin API; guide. No UI | S | AP-18 |
| AP-21 | Host contract for hosts with their own bots; sample host | M | AP-19 |
| **AP-3** | **Work together** | | |
| AP-14 | `canvas_changes`, `suggestion_list`, `comment_resolve`, `comment_list since` | M | AP-05 |
| **AP-4** | **Beyond** | | |
| AP-16 | In-chat page card (MCP Apps), text fallback | M | AP-06 |
| AP-17 | Agent evals: 20 fixed tasks run by real clients, results published. Starts with AP-1 | M | AP-07 |

**Order:** AP-0 and AP-1 serve both ways. Then AP-2B and AP-2A, which do not depend on each other
(decision 5), then AP-3 and AP-4. AP-01 is a live data-loss bug and should go first whatever
is decided about the rest.

## 9. Acceptance gates

| Gate | Pass when |
|---|---|
| AP-A1 | With the link open, title and outline are visible under 1 s after `canvas_create` answers; a section reaches a second browser under 300 ms after `canvas_write` answers |
| AP-A2 | For every op, accept changes the text as shown or refuses and stays pending. The test fails on today's build |
| AP-A3 | Undo all removes only the run's changes; a person's words typed inside the agent's paragraph survive |
| AP-A4 | Killing the agent mid-run leaves no placeholder in the page or the saved file |
| AP-A5 | An agent never changes a block a person edited without a suggestion, unless `write:direct` was granted and allowed |
| AP-A6 | Every Canvas Markdown block round-trips: import, read, import gives the same document |
| AP-A7 | A new Workspace user connects Claude Code and claude.ai from the Connect page without other help |
| AP-A8 | Disconnect stops the next call; refresh-token reuse revokes the family |
| AP-A9 | An agent-written image on a foreign address causes no request until a person clicks |
| AP-A10 | At least 18 of the 20 eval tasks finish with no human fix; failed-call rate under 5 % |
| AP-A11 | An agent asked by Asha cannot read, find or quote a page Asha cannot open, even when the page is shared with the agent |
| AP-A12 | Asha asks in the Workspace, gets one notification with a link that opens, comments, and gets a reply from the agent without opening any chat |
| AP-A13 | A paused agent's next call is refused within 60 s with a key and at once in live rooms; a removed agent leaves no page without an owner |
| AP-A14 | Existing `mcp`, `mcp_api_parity`, `ai_tools` and `cluster` tests pass; no growth in the editor's first load |

## 10. Decisions for the owner

| # | Question | Recommended |
|---|---|---|
| 1 | May the Workspace issue its own OAuth tokens (ADR-088)? | **Yes.** Without it our own users cannot connect Claude |
| 2 | Agent edits to people's text: suggest or direct? | **Suggest**, direct only on opt-in; the agent's own text always direct |
| 3 | Where do pages made by your own AI land? | **Private My canvases** |
| 4 | Accept dynamic client registration although the spec deprecates it? | **Yes, for now**, with an admin switch; remove it when clients have moved |
| 5 | Which way first after the base: your AI (A) or agent users (B)? | **B first.** It needs no consent screen or app registration, and shows the whole idea end to end |
| 6 | Who may create agent users? | **Admins**, each with a responsible person |
| 7 | Does the asker get Full access to the page they asked for? | **Yes** |
| 8 | May agents share outside the organisation or by public link? | **No**, unless an admin turns it on |

## 11. Sources (opened 2026-12-29)

[MCP 2026-07-28 changelog](https://modelcontextprotocol.io/specification/2026-07-28/changelog.md) ·
[MCP 2026-07-28 in Claude](https://claude.com/blog/bringing-mcp-2026-07-28-to-claude) (support is
"being rolled out"; no per-product list, so we keep serving 2025-11-25) ·
[Claude connector authentication](https://claude.com/docs/connectors/building/authentication.md) ·
[Notion MCP page tools](https://developers.notion.com/guides/mcp/tools-pages-reference.md) ·
[MCP Apps, Python SDK](https://py.sdk.modelcontextprotocol.io/v2/advanced/apps/) · Claude Docs
connector guide, read through its `guide` tool. Not verified: how ChatGPT's connector registers.
Test it in AP-11.
