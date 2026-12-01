# Paws, Rust rewrite, Phase 01-04: Core shell + Projects, Rooms, Kanban, Notes + Search, Palette, Relations, Notifications + Agents, Automation, Approvals

## Lock FigCraft v15, 21 Nov 2026

FigCraft v15 LOCKED 21 Nov 2026 oleh Arya ("oke lock dan lanjut fase 4"): `paws-full-v15.figcraft`, sha256 `e560e51195ab9cb2247762bee379024830a41f498b1a7239cf49ade3d06c7920`, adalah baseline desain Phase 04. Pemetaan pose anggota (Arya hero, mus waving, Meow ghost) dan pose agent (Task working, Research thinking, Code wizard, Knowledge reading, PM idea, QA sunglasses) ikut terkunci, karena Arya mengunci desain tanpa mengoreksinya. Pertanyaan terbuka 1, 2, 3, 5 dari DESIGN.md v12/v13 tetap terbuka dan TIDAK memblokir Phase 04; Q4 (Code Agent jadi wizard) TERTUTUP, diputuskan Arya 21 Nov 2026.

Logo 21 Nov 2026 (Arya, "itu logo biru sebelah paws ganti jadi logo meowlabs aja"): brand mark sidebar dan favicon diganti mark Meow Labs, mengikuti FigCraft v16 (`paws-full-v16.figcraft`, sha256 `2b24c19292d1a6af62de8cbbba779ebded070480e2dd386622f042a033319cba`). Sidebar (desktop dan drawer mobile, satu komponen `Sidebar`) memakai `meowlabs-mark-paper.png` dari `crates/paws-app/assets/`; favicon memakai `meowlabs-mark-ink.png`. `paw.png` (crop tapak Mochi) tetap di assets tapi tidak dipakai lagi. Maskot Mochi tidak berubah.

Scaffold of the Paws Rust rewrite, Phase 01 (core shell) and Phase 02
(Projects, Rooms, Kanban, Notes). Paws is the
Project and Agent Workspace System: one workspace where humans and AI
agents work together. Three pillars: Paws (project management), Switch
(agent discussion rooms), Nether (local-first notes).

This scaffold does not touch the TypeScript app, the VPS clone, the
FigCraft files, or the docs. It only creates files under `~/workspace/paws/rust/`.

Sources: `../docs/TRD.md`, `../docs/IPD.md`, `../docs/DESIGN-SYSTEM.md`,
and `../figcraft/DESIGN.md` (FigCraft v1 to v11, the design source of truth).

## What was scaffolded

- Cargo workspace with three crates:
  - `crates/paws-core`: shared domain types (Member, Agent, Project,
    Task, Room, Message, Document). No database code.
  - `crates/paws-app`: Leptos frontend, client-side rendering. App shell
    plus seven placeholder pages.
  - `crates/paws-server`: minimal Axum server. Serves `/api/health` and
    the static Trunk build in `dist/`, with an SPA fallback to
    `index.html` for client-side routing.
- Routing (Leptos Router): Dashboard `/`, Project `/project/:id`, Room
  `/project/:id/room/:room`, Board `/project/:id/board`, Notes
  `/project/:id/notes`, Agents `/agents`, Settings `/settings`, plus a
  NotFound page. IA follows FigCraft v2: Workspace, Project, Resources
  (Rooms, Board, Documents, Repository, Agents).
- Layout: sidebar 248px, topbar 56px, 8px spacing grid, content gutter
  16, content margin 24. On mobile (max-width 768px) the sidebar becomes
  a drawer with a backdrop, opened by the hamburger in the topbar.
- Design tokens from FigCraft, exact values: Paper #FAF7F2, Surface
  #FFFFFF, Ink #221D17, Accent #00D9FF, Mūs #0B7285, Meow #C84870, Arya
  #B45309, Success #15803D, plus the supporting tokens (surface-warm
  #F3EFE7, border #E7DFD2, ink-2 #57534A, muted #6E6759, hand #9A3050,
  info #1D4ED8, danger #DC2626, soft badge colors). Typography: Inter or
  Geist Sans for UI, Georgia for editorial titles, JetBrains Mono for
  code. Radius: card 8, control 6, badge 4. Icons are real Lucide 0.545.0
  paths, inlined in `crates/paws-app/src/icons.rs`.
- Dark mode tokens are defined in `style.css` under
  `[data-theme="dark"]` (paper #1E1A15, surface #2A251F, warm #332C24,
  with the lightened text variants), but no theme switch is wired yet.
  Light mode is the only rendered theme in Phase 01.
- Sample data copied from the FigCraft frames: projects Paws Rewrite,
  WARAS Fase 4, ZapSend; the 12 named board tasks; rooms paws-rewrite and
  roadmap-v1; the 6 specialist agents (Task, Research, Code, Knowledge,
  Project Manager, QA); members Arya, mus, Meow; the 6 documents. Every
  page carries a "Fase 01, placeholder" note saying its data is sample
  data. Nothing here is lorem ipsum, and no new features were invented
  beyond the shell and placeholders.

## What Phase 02 added (21 Nov 2026)

- Shared state: `WorkspaceStore` trait + `MemoryStore` in
  `crates/paws-core`, provided once as context from `App`. All pages
  read and mutate the same store, so a change on one page shows on
  every other. Persistence is in-memory only: everything is lost on
  reload, until the database decision (Postgres vs SQLite, still open)
  lands. No DB picked, no migrations, no auth. Full API in
  `STORE_CONTRACT.md`. `crates/paws-app/src/pages.rs` split into one
  module per page under `crates/paws-app/src/pages/`.
- Board (`pages/board.rs`): Board/List toggle from one data source,
  HTML5 drag-and-drop kanban between columns (dragged id carried in a
  Leptos signal; leptos 0.8 does not enable web-sys DataTransfer),
  task detail drawer (editable title, Markdown description rendered
  with pulldown-cmark 0.13 + edit toggle, priority, due date, assignee
  human or agent, checklist, comments, relations), New Task creates a
  real task in Todo. Timeline, Calendar, Table stay "Nanti". Filter
  and Sort are present but disabled.
- Room (`pages/room.rs`): chat from the store with AGENT-tagged agent
  cards, composer (sends as Arya), @mention dropdown for members and
  agents with colored rendering, flat reply threads (indented,
  "Membalas" line), agent working indicator (shows about 3 seconds
  after an @agent mention, no fake reply text), message actions Pin /
  Simpan / Jadikan task (the last really creates a board task with
  `related_room` kept), Context panel (room, related documents,
  members/presence, pinned messages, activity derived from the store
  and labeled as such).
- Notes (`pages/notes.rs`): document list with search
  (`search_documents`), Markdown reader (pulldown-cmark), `[[Title]]`
  wiki links (live links when the target exists, muted "(belum ada)"
  text when it does not, never auto-creates), backlinks panel, TOC
  (H1-H3), properties row (Status, Pemilik, Tag), edit toggle (body
  saved via `update_document`), New Document (`add_document`, ids
  d7+). Both store methods were added to the trait with a unit test.
- Project (`pages/project.rs`): real overview from the store (hero
  counts, rooms list, board summary with counts + 5 tasks, documents
  list, agents section, activity derived from room messages and tasks
  and labeled as such). Repository card stays "Nanti".
- Mochi: the 6 agent pose crops copied verbatim (sha256-verified) from
  `../figcraft/mascot/` into `crates/paws-app/assets/` and served by
  Trunk `copy-dir`; Agent Directory cards now show the real poses in
  the 40x40 slot (Task working, Research thinking, Code laptop,
  Knowledge reading, PM idea, QA sunglasses), agent color kept on the
  left-edge stripe and status badge. No Task Agent profile header
  exists in the app, so no 64px header was built.
- Markdown rendering is a small local helper in each page that needs
  it (board.rs, notes.rs); dedup into one shared helper is a Phase 03
  cleanup candidate.
- Known nits: the Room composer hint mentions "/" commands, which do
  not exist yet; the `@` dropdown stays open while typing the second
  word of a multi-word agent name; `[[...]]` inside fenced code blocks
  is linkified (plain text scan, not Markdown-aware); new documents
  get fixed owner/status/tag and titles cannot be edited after
  creation; due date is a free text input, not a date picker.

## What Phase 03 added (21 Nov 2026)

- Store (`crates/paws-core`): `Project` and `Room` are now fully owned
  (`String` fields; seed data moved to `LazyLock<Vec<...>>`), with
  `add_project` (ids `p4`, `p5`, ...) and `add_room` (ids `room-5`,
  `room-6`, ...). `TaskUpdate` gained `related_doc` and `related_room`
  (`Option<Option<String>>`: None leaves unchanged, Some(None) clears,
  Some(Some(id)) sets). New `tasks_linked_to_document`. New
  `Notification` type (`NotificationKind`: Mention, TaskAssigned,
  TaskCompleted, TaskMoved, RoomInvite; `NotificationTarget`: Task,
  Document, Room, Page) with `notifications()`, `unread_count()`,
  `mark_notification_read()`, `mark_all_notifications_read()`. The
  store seeds exactly 3 unread notifications (Mention, TaskCompleted,
  TaskAssigned) so the bell badge starts at 3, matching FigCraft.
  Mutations generate notifications: a message containing "@Arya"
  creates a Mention; moving an agent-assigned task to Done creates a
  TaskCompleted. New `global_search(query) -> Vec<SearchHit>`
  (case-insensitive substring, blank query returns empty, kinds
  ordered Task, Document, Room, Message, Agent, Member, starts-with
  ranked before contains). Full API in `STORE_CONTRACT.md`
  ("Phase 03 additions"). Tests: 13 passed, 0 failed.
- Command palette (`crates/paws-app/src/palette.rs`): overlay opened
  by Ctrl+K / Cmd+K from anywhere, by the topbar search box, and by
  the sidebar "Cari" box; Esc closes, arrow keys + Enter navigate,
  footer shows the keyboard hints. Empty query shows TERAKHIR (rooms
  and documents from the store, store order, no recency data yet),
  CREATE (all 5), HALAMAN (6 static pages). A query filters pages and
  content hits (subsequence fuzzy for actions/pages, `global_search`
  for content, grouped Tugas, Dokumen, Room, Pesan, Agent, Anggota).
  CREATE actions really create in the store (query text used as the
  title/name, defaults "Task baru", "Dokumen baru", "Proyek baru",
  "Room baru") and then navigate: task to the board, document to
  notes, project to its project page, room to the new room. Ask an
  agent navigates to /agents (Agent Directory); this is the Phase 03
  answer to AFD open question 10, no delegation panel was built.
  Coordinator fix during verification: CREATE rows used to be filtered
  by the query, which hid "New task" exactly when the user had typed
  a task title; CREATE rows now always show with a query. Jump-to is
  page-level (task to board, document to notes, room to its room,
  message to its room, agent/member to /agents); opening the specific
  task drawer or document reader from a hit is a later refinement.
- Global search: one search via `global_search` in the palette, wired
  from the topbar search box (no longer disabled). No module has its
  own separate search.
- Relations: the task drawer has "Dokumen terkait" and "Room terkait"
  pickers (scoped to the task's project, "Tidak ada" clears), and
  relation chips that navigate to the linked document or room. The
  Notes reader backlinks panel gained a "Tugas terkait" group listing
  `tasks_linked_to_document`, each linking to the board.
  `message_to_task` still sets `related_room`.
- Notifications (`crates/paws-app/src/notifications.rs`):
  `NotificationsBell` in the topbar shows the live unread count (badge
  hidden at 0) and a dropdown panel grouped HARI INI and KEMARIN, with
  warm unread rows and cyan dots, a "Tandai semua dibaca" action, and
  click-to-navigate (page-level) that also marks the row read. No
  outside-click closer yet.
- Cleanup: Markdown rendering deduped into `src/markdown.rs`
  (`render_markdown_simple`, `render_markdown_with_links`,
  `extract_headings`); board.rs and notes.rs use it. The Agents page
  label now reads "Fase 03." with an honest sample-data note. The Room
  composer hint no longer mentions "/" commands.
- Known nits: the palette HALAMAN list extends below the fold on
  800px height (scrollability not checked); the palette shows the
  query as the new item's title only implicitly (no title echo in the
  CREATE row); the `@` dropdown second-word bug and `[[...]]`
  linkified inside fenced code blocks are still open; the
  notifications panel has no outside-click closer.

## What Phase 04 added (21 Nov 2026)

FigCraft v15 LOCKED by Arya ("oke lock dan lanjut fase 4"):
`paws-full-v15.figcraft`, sha256
`e560e51195ab9cb2247762bee379024830a41f498b1a7239cf49ade3d06c7920`.
Member pose mapping (Arya hero, mus waving, Meow ghost) and agent
poses (Code Agent wizard) locked with it. Open questions 1, 2, 3, 5
from DESIGN.md v12/v13 stay open and do not block Phase 04; Q4
(Code Agent wizard) is CLOSED, decided by Arya 21 Nov 2026.

- Store (`crates/paws-core`): `Approval` (risk Rendah/Sedang/
  Tinggi, status Menunggu/Disetujui/Ditolak) with `decide_approval`
  / `undo_approval` / `pending_approval_count`; `Routine` with
  `set_routine_enabled`; `AgentSkill` (Teruji/Baru) and
  `MemoryEntry` (Ditinjau/Belum ditinjau) with
  `mark_memory_reviewed`; `AgentPermission` (4 toggles per agent)
  with `set_agent_permission`; `Delegation` log with
  `delegate_task` (sets assignee, flips the agent Active, appends
  a log row and a TaskAssigned notification; assignment and status
  only, no agent reply is generated). Full API in
  `STORE_CONTRACT.md` ("Phase 04 additions"). Tests: 17 passed,
  0 failed.
- Agent profiles (`pages/agent_profile.rs`, `/agents/:id`): header
  with the 64px Mochi pose, capabilities, tools, instructions,
  live permission toggles (store), work history, reports, workspace
  panel, live assigned tasks (with "Batalkan delegasi"), and the
  delegation log. Task Agent content is verbatim FigCraft v8; the
  other five are modelled on the same shape and labelled sample.
  Directory cards link to their profile; Code Agent shows the
  wizard pose; template gallery uses the system secondary "Tambah"
  style (audit v11 finding 10).
- Delegation (`pages/delegate.rs`, `/delegate`): task title, agent
  radio (6 agents with poses), priority chips, Delegasikan creates
  the task and delegates it, with confirmation and a link to the
  board. "Ask an agent" in the command palette now opens this
  panel (the Phase 04 answer to AFD open question 10). The task
  drawer also has a "Delegasikan ke agent" picker: the agent shows
  as assignee with an "Agent sedang bekerja" badge while the task
  is not Done.
- Persetujuan (`pages/approvals.rs`, `/approvals`): the 3 pending
  v8 items with reason + risk + Setujui/Tolak, decision history,
  live sidebar badge (hidden at 0). Approving a delete/merge/send
  item asks first in a confirmation modal with the consequence in
  one line (audit v11 D2); after a decision an undo toast offers
  "Urungkan". No Mochi on this page (FigCraft v9 rule).
- Routines (`pages/routines.rs`, `/routines`): the 5 v8 routines
  with schedule/last/next run and working toggles, search + filter
  chips, and a 0-result state with "Hapus filter". The page states
  that routines never send, delete, or pay without approval, and
  that webhook triggers are not used. "Buat routine" says plainly
  that creating a routine is undecided (AFD open question 8).
- Skills & Memory (`pages/skills.rs`, `/skills`): 4 skills with
  Teruji/Baru badges and usage counts, 4 memory entries with
  Ditinjau/Belum ditinjau badges; unreviewed memory is marked as
  not used for decisions, and "Tandai ditinjau" really updates the
  store. The page notes that who marks a skill Teruji is still
  open (AFD open question 9).
- Gerak motion spec (DESIGN.md v13) in `style.css`: press scale
  0.97 (100-160ms ease-out), focus ring 2px #00D9FF, hover only
  under `(hover: hover) and (pointer: fine)`, stagger 30-80ms per
  row (opacity + translateY 8px) on Board, Agent Directory,
  Persetujuan, and Routines, palette opens with no animation,
  `prefers-reduced-motion` removes movement. Audit v11 D1-D4
  applied: drawer nav links get an invisible >=44px hit area on
  mobile (visual pitch unchanged), buttons/pills get 44px minimum
  height on touch layouts only (D4), per-frame empty/error states
  follow the v12 States panel (D3: approvals empty state,
  routines 0-result, palette 0-result, profile not-found).
- Avatars synced to locked v15: member avatars use the verbatim
  pose crops everywhere members appear (sidebar ONLINE, topbar
  Arya): hero/waving/ghost copied from `../figcraft/mascot/` with
  matching sha256 (`hero 290c47ac…`, `waving 6c7c575f…`, `ghost
  65015e7e…`, `wizard 0b1292b1…`). Code Agent uses wizard.png, not
  laptop.png, in the Directory, profiles, and delegate picker.
  Nothing redrawn.
- Integrations: NOT built in Phase 04. IRIS/Sebarin/Zapsend
  priority was decided by Arya 21 Nov 2026 (IRIS, Sebarin,
  Zapsend); IRIS was built in Phase 06, Sebarin in Phase 07
  (see "What Phase 06/07 added" below), Zapsend still not
  built. A readiness note in `../docs/INTEGRATIONS.md`
  ("Catatan kesiapan Fase 04") states what each needed before
  code started. No endpoints invented, no credentials.
- Known nits: the undo toast has no 10-second auto-expiry (audit
  D2 asks for one): no timer dependency is available in the app
  crate, so the toast stays until dismissed, which is strictly
  safer than auto-expiring; the expiry is still open. The delegate
  page preselects the agent from `?agent=`; the room team-agent
  turn-taking view from FigCraft v8 is not built (AFD open
  question 5, handoff flow undesigned). Permission toggles are
  labelled Founder-only but not enforced (no auth in this phase).

## What Phase 05 added (21 Nov 2026)

Decisions (mus's, correctable by Arya in one word; recorded as
decision sentences in `../docs/TRD.md`, `IPD.md`, and
`PRODUCTION-READINESS.md`): (1) DB SQLite via sqlx, path from
`PAWS_DB_PATH`, default `./data/paws.db`; (2) auth password
sessions, Argon2id, signed HttpOnly cookie, first-run `/setup`
sets the founder password (Arya), no hardcoded password
anywhere; (3) realtime SSE at `/api/events`, one-way, client
refetches on events; (4) CSR stays, SSR and Supabase fate still
open. Full contract in `STORE_CONTRACT.md` ("Phase 05
additions").

- New crate `paws-sqlite`: `SqliteStore` implements
  `WorkspaceStore` as a write-through cache over an in-memory
  `MemoryStore` (identical semantics, zero logic duplication).
  Migrations `001`-`009` in `crates/paws-sqlite/migrations/`
  follow BSD 001-008 adapted to SQLite, plus `009_auth.sql`.
  On first run against an empty DB the same seed data as
  `MemoryStore` is loaded, so the app looks identical on first
  boot. `MemoryStore` stays for tests/dev; `PAWS_STORE=memory`
  keeps the workspace in memory (auth still uses SQLite).
- Server (`crates/paws-server`, `src/main.rs` rewritten, new
  `src/auth.rs`, `src/events.rs`): `GET /api/health`,
  `GET /api/setup/status`, `POST /api/setup` (409 once a
  founder exists), `POST /api/login` (case-insensitive
  username, one generic error), `POST /api/logout`,
  `GET /api/me`, `GET/POST /api/state`,
  `GET /api/events` (SSE, KeepAlive 15s). `POST /api/state`
  diffs old vs new snapshots and broadcasts the events
  (`task.created`, `task.moved`, `task.updated`,
  `message.sent`, `approval.decided`, `notification.created`,
  `delegation.created`, `state.changed`). Session secret from
  `PAWS_SESSION_SECRET`, else `.paws_session_secret` next to
  the DB (mode 0600), else ephemeral. Cookie: HttpOnly,
  SameSite=Lax, 30 days, no `Secure` (plain HTTP localhost).
  `/api/state` and `/api/events` require a session.
- Client (`crates/paws-app`, new `src/sync.rs`, `src/auth.rs`):
  auth gate (shell only when logged in; Setup/Login full
  pages otherwise), boot fetches `/api/me` then `/api/state`,
  push effect POSTs the whole snapshot on every store change
  (skipped until synced; skipped when JSON equals
  `last_synced`). SSE subscriber refetches on events; topbar
  shows "Live" while connected plus a "Keluar" button.
  Debug props `window.__paws_sse_connected` /
  `__paws_sse_last` for Playwright.
- Stale copy fixed: five Phase 02/04 notices that said data
  lives in session memory and is lost on reload (room,
  approvals, routines, project, notes) now say data is stored
  on the server (SQLite) and survives reload.
- Found and fixed during verification (21 Nov 2026):
  Leptos contexts are type-keyed, so two `RwSignal<bool>`
  contexts collided and the command palette read
  `sse_connected` as its open flag, opening itself the moment
  SSE connected; fixed with `PaletteOpen` / `SseConnected`
  newtype contexts. SSE events are named, and
  `EventSource.onmessage` only fires for unnamed events, so
  the client now registers a listener per event kind.
  `replace_snapshot` swapped in-memory state before
  persisting, so a failed persist left memory and SQLite
  diverged and every later POST 500d; it now persists first,
  then swaps. Tests: paws-core 18 passed, paws-server 5
  passed, paws-sqlite 3 passed.
- Known limitations: snapshot sync is last-writer-wins (no
  per-field merge); rapid successive pushes are
  fire-and-forget. Permission toggles labelled Founder-only
  are still not enforced beyond "logged in as founder" (no
  roles yet). The setup-card logo mark reads faint on the
  light card (locked v16 asset, used verbatim; not redrawn).

## What Phase 06 added (21 Nov 2026)

Decision (Arya, 21 Nov 2026, "IRIS dulu"): IRIS is the FIRST
integration; Sebarin and Zapsend come after and are NOT built
here. Recorded in `../docs/INTEGRATIONS.md`, `IPD.md`, and the
Paws GOAL.md.

- IRIS API verified from the live IRIS source on the VPS (not
  from memory): webmail API on 127.0.0.1:8000 behind
  `https://mail.meowlabs.id`, session cookie + CSRF auth, list /
  read / thread / send (queued, 10s undo window) / seen,
  `MessageSummary` / `MessageDetail` field names, JMAP at
  127.0.0.1:8092 behind the API, transactional API template-only
  (not used). Full table in `../docs/INTEGRATIONS.md`.
- `paws-core`: `EmailMessage` / `EmailDetail` / `EmailAttachment`
  (exact IRIS field names), `Task.related_email`,
  `email_to_task` (title from subject, description links back
  to the message), `record_emails` (dedup + one `NewMail`
  notification per new message), `NotificationKind::NewMail`,
  `NotificationTarget::Email`. Snapshot gains `emails`
  (metadata only, never bodies).
- `paws-sqlite`: migration `010_email.sql` (table `emails`,
  `tasks.related_email`).
- `paws-server`: new `src/iris.rs` (reqwest + rustls, session
  cookie + CSRF, re-login on 401). Env only: `IRIS_API_URL`
  (default `https://mail.meowlabs.id`), `IRIS_MAILBOX_ID`,
  `IRIS_EMAIL`, `IRIS_MAILBOX_PASSWORD`; unconfigured when any
  of the three is missing. Endpoints (Paws session required):
  `GET /api/mail/status`, `GET /api/mail/messages`,
  `GET /api/mail/messages/:id`, `POST /api/mail/send`,
  `POST /api/mail/messages/:id/seen`. Mail watcher polls the
  inbox every `IRIS_POLL_SECS` (default 60, min 15) and
  broadcasts `mail.received` + `notification.created` for new
  mail. SSE kinds gain `mail.received`.
- `paws-app`: page `/mail` (folder list, plain-text read,
  compose + send, Jadikan task), sidebar Mail item, Settings
  reads the IRIS status live (Sebarin/Zapsend shown "Nanti").
- Blockers, stated plainly, not worked around: no mailbox
  credential has been supplied, so the server answers 503 and
  the Mail page shows the not-configured panel; and the live
  IRIS login additionally requires a browser-minted Turnstile
  token a server cannot mint, so live calls stay untested
  until IRIS offers a service credential (or a Turnstile
  exemption). The approval gate for sending mail is still
  undecided; sending goes straight to the IRIS queue (with its
  10-second undo window) for now.

## What Phase 07 added (22 Nov 2026)

Decision (Arya, 22 Nov 2026, "lanjut integrasi"): Sebarin is
the SECOND integration; Zapsend comes after and is NOT built
here. Fase 07 membangun Sebarin; Zapsend tetap nanti. IRIS is
untouched. Recorded in `../docs/INTEGRATIONS.md`, `IPD.md`,
and the Paws GOAL.md.

- Sebarin API verified from the live Sebarin source (not from
  memory): local unified tree `~/workspace/sebarin-unified/`,
  head ce37d14, live release `ce37d14-20261120`; base
  `https://sebarin.meowlabs.id` (nginx `/api/` to 127.0.0.1:8081);
  auth is an `x-api-key: sb_live_...` header (SHA-256 lookup,
  created via `POST /v1/api-keys` with a 24h JWT); `GET
  /api/v1/accounts`, `POST /api/v1/posts` (201 `scheduled`;
  Threads 500-char/media limits validated at create with 400),
  `GET /api/v1/posts/{id}` (post + targets), `POST
  /api/v1/posts/{id}/cancel`; post status aggregated from
  targets (published / partial / failed / scheduled); worker
  claims due targets every 5s. Full table in
  `../docs/INTEGRATIONS.md`. `GET /api/health` verified live
  from this sandbox (200 `{"status": "ok", "service":
  "sebarin-api"}`).
- `paws-core`: `SocialPost` / `SocialPostStatus` (Draft,
  Approved, Scheduled, Published, Partial, Failed, Canceled,
  Rejected), `sebarin_status_to_social`, `add_social_post`
  (draft + linked `ap-social-<id>` approval atomically),
  `decide_approval` flips the linked draft, `undo_approval`
  refuses Scheduled-or-beyond, `record_sebarin_created` /
  `record_sebarin_status` (watcher only),
  `set_social_accounts` / `set_social_schedule` (Draft only,
  approval text follows), `cancel_social_draft`,
  `message_to_social_draft`, `NotificationKind::SocialPublished`.
  Snapshot gains `social_posts` + `next_social_num`.
- `paws-sqlite`: migration `011_social.sql` (table
  `social_posts` + index).
- `paws-server`: new `src/sebarin.rs` (reqwest + rustls,
  `x-api-key` header, pure parse helpers tested against
  recorded Sebarin payloads). Env only: `SEBARIN_API_URL`
  (default `https://sebarin.meowlabs.id`), `SEBARIN_API_KEY`;
  unconfigured when the key is missing. Endpoints (Paws session
  required): `GET /api/social/status`, `GET
  /api/social/accounts`, `POST /api/social/posts/{id}/cancel`.
  Social watcher publishes approved drafts to Sebarin every
  `SEBARIN_POLL_SECS` (default 60, min 15) and reads back
  scheduled posts (max 5 per cycle), broadcasting
  `social.scheduled` + `social.status`. SSE kinds gain both.
  Sebarin errors surface verbatim; 4xx is permanent (draft
  Failed), 5xx/network is transient (retry next poll).
- `paws-app`: page `/social` (composer with WIB schedule and
  account picker, draft list, account picker + schedule editor
  for Drafts, local cancel for Draft/Approved, server cancel
  for Scheduled), "Jadikan draft sosial" on Room messages,
  `ap-social-*` consequence in Persetujuan, sidebar Sosial item
  (new `share-2` Lucide icon), Settings reads the Sebarin status
  live (Zapsend shown "Nanti").
- The approval gate question (open question 5) is ANSWERED for
  social publishing: Persetujuan is mandatory, no publish path
  bypasses it. It stays open for sending mail.
- Blockers, stated plainly, not worked around: no Sebarin API
  key has been supplied, so the server answers 503 and the
  Sosial page shows the not-configured panel; and Sebarin's own
  prod Discord accounts hold invalid webhooks with no Telegram
  account, so even a keyed first publish would fail at the
  Sebarin worker (post aggregates to `failed`, the watcher
  records Sebarin's error verbatim). Live calls stay untested
  until Arya supplies the key and a valid webhook or Telegram
  account.

## What Phase 09 added (23 Nov 2026)

Lark/OpenBot adoption, from the research report
`~/workspace/research_notes/lark-openbot-paws-research-20261123-1043/report.md`
§4.1 A1–A21 / §4.2 drop, design FigCraft v17
(`paws-full-v17.figcraft`, sha256
`b543b0c9864b390437a94a2dda89f2384b1a06dd0e1f829295fe7289b8421dad`).
Sandbox only, NOT deployed. 15 items adopted (A1, A2, A3, A5,
A6, A7, A8, A9, A10, A11, A12, A13, A15, A16, A18). Out of
scope, recorded open: A4 (per-tool approval flags + ask_human),
A14 (external actor signed webhook), A17 (cron
jitter/diagnosis), A19 (fast verifier/injection screen), A20
(Grok Bot import), A21 (Telegram adapter). Deliberately NOT
adopted: one computer per agent, full-access / approvalPolicy
never, PolyForm code, CopilotKit Intelligence / Helm / K8s,
run_shell without sandbox, Firecracker / macOS, Jev
proprietary, Lark platform lock-in.

- `paws-core`: new `phase09.rs` (types, seeds, helpers, 13
  tests). Constants `MAX_BOT_HOPS = 20`, `ROUTINE_MIN_MINUTES
  = 15`, `MAX_ENABLED_ROUTINES = 20`, `ROUTINE_MAX_FAILURES =
  10`, `MAX_CONCURRENT_RUNS = 4`. New dep `sha2 = "0.10"` for
  `sha256_hex`.
- A2 first-mention handoff + hop limit 20 (reset by human
  message) + held handoff when the target agent is busy; Room
  shows handoff state, hop count, held notice. No fake agent
  replies.
- A3 fail-closed policy gateway, initiator-aware, in front of
  Persetujuan: `PolicyRule` (tool/intent/agent/initiator,
  deny-before-allow, missing/broken rule = refuse), audit row
  written BEFORE the action. Decisions still surface in
  Persetujuan; a Policy panel there lists rules + audit log.
- A1 actor/inbox model with persistent inbox; one run at a
  time per agent + global concurrency cap 4. Per-actor inbox
  counts on Room/Agent pages.
- A6 FIFO queue per agent, persisted in SQLite (migration
  `014_phase09_lark_openbot.sql`, 16 new tables), pause/resume/
  cancel, survives restart. Agent Directory shows the queue
  strip; delegate enqueues instead of pretending instant
  execution.
- A7 single-owner channel: Stop/Resume/Reassign/Archive on
  delegated tasks; reassign moves ownership (logged).
- A8 routine guardrails: 15-minute floor, 20-enabled cap,
  auto-off after 10 consecutive failures (with journal entry),
  routine run never interrupts a running turn, skipped +
  journalled when its agent is unavailable.
- A12 per-thread todo list above the Room composer, durable
  across restart.
- A10 version-guarded skills: `revise_skill` requires the
  version read (mismatch = refuse); old versions kept;
  library updates do not silently update installed copies;
  skill-creator draft saves ONLY on Arya's save button.
- A11 deferred MCP loading: registry lists names only,
  `load_tools(name/keyword)` loads schemas on demand, loaded
  set recorded per agent. No real MCP server.
- A15 live progress cards (steps unchecked/in-progress/done)
  + interrupt/resume with full context preserved; Room shows
  the card; SSE event `progress.updated`.
- A16 three-layer commands (Shortcut / API / Raw) + dry-run
  flag; per-domain SKILL.md packs on the Skills page;
  structured JSON envelope `{ok, data, meta}`.
- A5 approval card with the exact command + Always-allow as a
  persisted rule (deny wins) + per-project trusted command
  patterns (scoped to project, file writes still ask).
- A18 3-layer bot definition (runtime, identity, repo
  instructions); Agent Directory + profile show the three
  layers. Computer surface = "Ruang kerja" folder+tools on the
  shared VPS, NOT one computer per agent.
- A13 activity log per thread/bot/run; Room "Log aktivitas"
  panel + agent profile Activity surface.
- A9 transfer manifest SHA-256: computed on send/receive,
  shown on the Transfers page, checksum verified on receipt
  (mismatch = Failed, logged). The server watcher hashes each
  new inbox file and records it with the manifest.
- SSE kinds 13 → 17 (`progress.updated`, `queue.updated`,
  `handoff.updated`, `policy.audit`).
- Agent profile pages for all 6 agents show the 8 surfaces
  (Conversations, Routines, Memory, Skills, Apps, Computer,
  Approvals, Activity) as a tab strip mapped to existing Paws
  modules. Research Agent gets the full 8-surface profile
  (new in v17); the other 5 keep their existing profile + the
  new strip. Per-agent Mochi poses reused verbatim from
  `crates/paws-app/assets/`, no redraw, no new pose.
- Tests: `cargo test --workspace` green, 76 passed, 0 failed
  (core 44, server 25, sqlite 7). `cargo check --workspace`
  clean, zero warnings, host + wasm. Playwright
  `verify/paws-p9-verify.py` (scratch DB + scratch port 8181,
  server stopped afterwards) covers setup/login, both
  8-surface profiles, policy routine-refused vs
  person-permitted, handoff hop display + human reset, FIFO
  pause/resume/cancel, routine <15 min reject + auto-off after
  10 failures, thread todo persistence after restart, skill
  revise stale version refused, progress interrupt/resume, and
  transfer manifest SHA-256 shown. Full contract in
  `STORE_CONTRACT.md` ("Phase 09 additions").

## What Phase 10 added (23 Nov 2026)

"Bisa dipakai": goal Arya 23 Nov 19:24 WIB, per
`~/workspace/paws/docs/PHASE10-AUDIT.md` (HAPUS / SELESAIKAN /
GANTI / BUTUH ARYA). Sandbox only, NOT deployed, live DB
untouched. No FigCraft v18, no big new features.

- Fresh DB starts EMPTY: seed user content removed from
  `seed.rs` (3 projects, 12 tasks, 6 documents, 3 messages, 3
  notifications, 6 approvals, 5 routines, 4 skills, 4
  memories). Kept: 6 agents, 3 members, policy rules pol1-pol9,
  MCP registry, commands. Settings gains a "Bersihkan data
  contoh" zone (confirm modal) that deletes only rows with
  exact seed ids, for the live DB on Arya's approval at deploy
  time.
- Delete operations + SQLite persistence: task, document,
  project, room, message, routine, skill, memory (with
  cascades). Migration `015_phase10_settings.sql` adds the
  `workspace_settings` table and
  `agent_definitions.capabilities_json`. `WorkspaceSettings`
  (guest read, new-member approval, agent move/send toggles)
  persists from Settings and is enforced.
- Dashboard: live KPIs, 5 working quick actions, Continue
  Working / My Focus / Activity / Agent Activity from live
  data, honest empty state. All `PhaseNote` placeholders
  deleted. Sidebar: Repository nav deleted. Project: live
  progress, Repository card deleted, delete project + create
  room/task/document from the page.
- Board: Timeline/Calendar/Table tabs deleted; Filter
  (text+assignee+priority) + Sort (due/priority/title) work in
  Board and List; due date is `type="date"`; delete task from
  the drawer, permission-gated (`delete_task` off hides the
  button). Notes: title/status/tag editable + persist, delete
  document, `[[...]]` not linkified in code. Room: @ dropdown
  fixed (first word, Esc closes), message search, edit/delete
  own message. Agents: template "Tambah" button + sample
  banner deleted; profile capabilities/tools/instructions are
  store-backed and editable; history/reports from live data.
  Approvals: only from real actions, honest empty state.
  Routines: guardrails + delete. Skills: Teruji/Baru toggle
  (stored `Tested`/`New`), create/delete skill, add/delete
  memory. Settings: no invite button, no fake
  Supabase/GitHub/Proton rows, no Plugin marketplace; dark
  theme works and persists. Mail/Social/Transfer status copy
  is dynamic from server status endpoints. Mail: agent/routine
  sends go through Approval; manual Arya send has a confirm
  modal (recipient+subject) and is recorded as `ap-mail-*`
  history. Notifications close on outside click. Palette
  scrolls at 800px. NotFound is neutral with a Dashboard link.
- Two real bugs found by the Phase 10 Playwright run and
  fixed: (1) user-created rows reused retired seed ids
  (t1, d1...), so "Bersihkan data contoh" deleted user data;
  fresh ids now start above the seed ranges (t13, m4, d7, n4,
  r6, s5, mem5) with `from_snapshot` clamps and a regression
  test. (2) Mail compose was unreachable without IRIS
  credentials (button inside the configured-only branch);
  compose now renders always and fails cleanly (server 503)
  when unconfigured. Plus a dark-theme contrast fix found by
  reading the screenshot: selected pills and primary buttons
  were unreadable in dark mode.
- Tests: `cargo test --workspace` green, 78 passed, 0 failed
  (core 45, server 25, sqlite 7, app 1). `cargo check
  --workspace` clean, zero warnings, host + wasm. Playwright
  `verify/paws-p10-verify.py` (scratch DB + port 8182, server
  stopped afterwards, one mid-run restart) 104/104, zero
  page/console errors. Full contract in `STORE_CONTRACT.md`
  ("Phase 10 additions").

## What Phase 11 added (23 Nov 2026)

"Pull zapsend, timeline dll kenapa ga sekalian juga?"
(Arya, 23 Nov 20:35 WIB). Phase 10 deliberately scoped those
out as big features, not placeholder fixes; Phase 11 builds
them for real. Sandbox only, NOT deployed, live DB untouched.
Full contract in `STORE_CONTRACT.md` ("Phase 11 additions")
and `~/workspace/paws/docs/PHASE11-AUDIT.md`.

- Zapsend pull, through the same Persetujuan gate as the
  Phase 08 send. `/transfers` gains "Buat draft pull"
  (trusted host + optional file filter); the draft is a
  `Receive` transfer (`ap-zapsend-pull-<id>`) and the server
  watcher runs `zapsend pull --to <host> --dir <inbox>`
  only after approval (job 1b, between the send job and the
  inbox scan). Pulled files are hashed on disk and recorded
  as Transfer Received with a SHA-256 manifest (single-file
  pull: manifest on the draft itself, verifiable with
  `verify_transfer_manifest`; multi-file: one Received
  transfer + manifest per file from the inbox scan). A
  partial pull fails the draft with the per-file errors
  (arrived files still recorded); an empty pull fails
  terminally instead of looping; a timeout stays Approved
  for the next poll. BUG FIX found while adding job 1b: the
  send job filtered on status only, so an approved pull
  draft would have been fed to `send` with an empty file
  name; job 1 now filters `direction == Send`. Loopback-only
  verification (scratch receiver on 127.0.0.1:53401); a pull
  to a real device still needs a trusted host + Tailscale,
  and the `--plain` PR is still stopped.
- Board Timeline/Calendar/Table are real views over the
  same store tasks (Phase 10 filter + sort apply in all
  five views, same task drawer, so a change in one view
  shows in the others). Timeline groups by due date
  (undated last); Calendar is a monthly grid (Zeller's
  congruence, no date library) with tasks on their due
  date; Table is one table (Judul/Status/Assignee/
  Prioritas/Jatuh tempo). No sample data.
- A4 per-tool approval: `McpTool.requires_approval`,
  seeded on the two write tools (`linear.create_issue`,
  `notion.create_page`). A flagged tool called by anyone
  but a person is refused by the policy gateway before the
  rules run, with the flag as the audit reason; Skills page
  has one checkbox per tool; Approvals page has a test
  button for it.
- A17 routines: deterministic jitter (+/-10% of the
  schedule, min +/-1, never below the 15-minute floor),
  `last_failure` + `diagnosis` stored per routine
  (keyword-mapped next steps, honest "belum dikenali"
  default), and `redact_secrets` applied to the exact
  command + audit reason shown on the Approvals page. No
  scheduler runs routines yet; jitter + diagnosis are the
  model the scheduler will use.
- A19 fast verifier: a pure heuristic screen
  (`screen_research_draft`) on the Research Agent profile
  only, stateless: blocks instruction phrases slipped into
  untrusted text, flags number-carrying sentences with no
  citation, redacts leaked secrets. "Lolos" means no
  pattern fired, never "verified true". No model call, no
  provider.
- Two real bugs found by the Phase 11 Playwright run and
  fixed: (1) the CLI reports "no file matches --file" as a
  stderr error answer, not an empty files list, so the
  permanent-error arm translates that one message into the
  Indonesian empty-pull text; (2) the Routines row rendered
  the diagnosis as a flex item and blew the page wider
  than the viewport, so the row now wraps and the failure +
  diagnosis sit on a full-width second line.
- Tests: `cargo test --workspace` green, 86 passed, 0
  failed (core 52, server 26, sqlite 7, app 1). `cargo
  check --workspace --all-targets` clean, zero warnings,
  host + wasm. `cargo build --release -p paws-server` exit
  0, `trunk build --release` exit 0. Playwright
  `verify/paws-p11-verify.py` (scratch DB + port 8183,
  loopback receiver 127.0.0.1:53401, one mid-run restart)
  72/72, zero page/console errors.
- Still open (Phase 12): A14 signed webhook (needs an
  HMAC secret + a reachability decision, Paws has no public
  URL), A20 Grok Bot import (needs a real Grok Bot zip
  sample), A21 Telegram adapter (needs a bot token),
  wiring the A19 screen into the room send path (needs real
  agent replies), a routine scheduler that actually executes
  routines, pull to a real device (trusted host +
  Tailscale, `--plain` PR still stopped).

## What Phase 12 added (23 Nov 2026)

Telegram adapter (A21), the same bot Hermes already runs
(`@aleistermbot`, NOT a second bot; Arya 23 Nov 2026).
Sandbox only, NOT deployed, live DB untouched. Full contract
in `STORE_CONTRACT.md` ("Phase 12 additions") and
`~/workspace/paws/docs/PHASE12-AUDIT.md`.

- `paws-server`: new `src/telegram.rs` (reqwest + rustls,
  following `iris.rs`): `TelegramConfig::from_env` (env
  `PAWS_TELEGRAM_BOT_TOKEN`; unconfigured without it),
  `TelegramClient` with `getMe` (username cached),
  `getUpdates` (long-poll, timeout 30), `sendMessage`, pure
  `parse_updates` + `next_offset`, and `status()` (makes no
  network call). Minimal `Update` / `Message` / `Chat` /
  `User` structs. The token never enters a log line, an error
  string, or an API response (`reqwest::Error` is never
  formatted: its Display carries the URL, and the URL carries
  the token).
- Watcher `watch_telegram`: long-polls every
  `PAWS_TELEGRAM_POLL_SECS` (default 30, min 5). One allowed
  chat maps to one persistent room under a "Telegram"
  project, named from the username/first name or group title,
  never the bare id; inbound text is recorded as a room
  message from "nama (Telegram)" and waits for Arya/an
  agent (no auto-reply, no fake agent answer). Replies Arya
  or an agent writes in a linked room are relayed back with
  `sendMessage`; Telegram-originated messages are never sent
  back. Only allowlisted chats get a room (DM 7890561449 +
  `PAWS_TELEGRAM_ALLOWED_CHATS`); other chats are counted in
  `telegram_denied`, no room, no reply. Non-text messages
  advance the offset but become no room message; group topics
  are not split into rooms.
- `paws-sqlite`: migration `017_telegram.sql`
  (`telegram_state` offset, `telegram_chats` chat -> room +
  relay cursor, `telegram_denied`), so a restart never
  re-processes an update or re-sends a reply.
- Endpoints: `GET /api/telegram/status` (configured,
  polling, bot_username, last_update_id, linked_chats,
  denied_chats, reachable, last_error). SSE kind
  `telegram.received` (watcher also sends `message.sent` +
  `notification.created`); `app.rs` registers the 18th kind.
- `paws-app`: Settings gains a "Telegram (@aleistermbot)"
  row under IRIS/Sebarin/Zapsend with the live status, the
  linked/denied counts, the same-bot note, and the handover
  warning (one consumer only; switch Hermes polling off
  first). No button here touches Hermes.
- Handover is designed + documented, NOT executed: backup
  Hermes `config.yaml`, set `gateway.platforms.telegram.
  enabled=false` + `polling.enabled=false`, restart the
  `gateway run` process (PID 1851279 on 23 Nov 2026, NOT a
  systemd unit), deploy Paws Phase 12 (token already in
  `/home/meowlabs/paws.env`; add the Meowlabs Project group
  id to `PAWS_TELEGRAM_ALLOWED_CHATS`, it was not known in
  the sandbox), restart `paws.service`, verify one DM + one
  group round-trip with no lost/duplicated updates. Rollback:
  stop the Paws adapter, restore the Hermes config from
  backup, restart the gateway.
- Tests: `cargo test --workspace` green, 97 passed, 0 failed
  (app 1, core 52, server 37, sqlite 7). `cargo check
  --workspace --all-targets` clean, zero warnings (host +
  wasm). `cargo build --release -p paws-server` exit 0,
  `trunk build --release` exit 0. Playwright
  `verify/paws-p12-verify.py` (scratch DB + port 8184, local
  mock Telegram `verify/mock-telegram.py` on 127.0.0.1:8899
  with a FAKE token, never api.telegram.org, one mid-run
  restart) 36/36, zero page/console errors: unconfigured
  Settings + status, mock DM to room + stranger denied,
  status with cached username, Arya reply relayed to the
  mock, no duplicates after restart.
- One real bug found by the run and fixed: migration 017 did
  not reach the first release binary (`sqlx::migrate!` missed
  the new file in the cached `paws-sqlite` build), so the
  offset failed to save (33/36). Fixed with a forced rebuild
  plus a regression guard in the sqlite migration test
  (asserts the three telegram tables on a fresh DB).
- Still open (Phase 12 remainder): A14 signed webhook, A20
  Grok Bot import, wiring the A19 screen into the room send
  path, a routine scheduler that actually executes routines,
  pull to a real device, Sebarin key + valid account, sample
  data in the live DB. Live Telegram traffic with the real
  token is still untested (mock only); the group chat id must
  be filled in at deploy time.

## What Phase 13 added (23 Nov 2026)

Two external runners, mus + Hermes / Meow (Arya 23 Nov
2026). Sandbox only, NOT deployed, live DB untouched.
Full contract in `STORE_CONTRACT.md` ("Phase 13
additions") and `~/workspace/paws/docs/PHASE13-AUDIT.md`.

- `paws-core`: new `phase13.rs` (`RunnerId` mus/hermes,
  `RunnerClaim` / `RunnerRun` / `RunnerState`, lease 15
  menit + offline after 300 detik tanpa heartbeat,
  `parse_needs_approval` untuk marker `BUTUH
  PERSETUJUAN:`). `claim_queue_item` atomik (satu item
  satu pemilik; claim kedua 409 `already_claimed` dengan
  nama pemegang + lease; item dituju ke runner lain 409
  `wrong_runner`; report/progress bukan pemilik 403).
  Lease habis = item kembali Queued, run Failed, card
  Interrupted. Report result = pesan Room + task Done +
  queue Done + card Done; failed = task Todo + queue
  Queued. `needs_approval` membuat item Persetujuan
  Pending + task Review, runner berhenti tanpa
  mengeksekusi. `QueueItem` tambah `runner` +
  `task_id`; `delegate_task_with_runner` menautkan
  antrean ke task.
- `paws-sqlite`: migration `018_runner.sql`
  (`runner_claims`, `runner_runs`, `runner_state`,
  kolom `queue_items.runner` + `task_id`; aditif, DB
  Phase 12 terbuka tanpa berubah).
- `paws-server`: new `src/hermes.rs` (client API Hermes:
  `PAWS_HERMES_API_URL` default `http://127.0.0.1:8642`,
  `PAWS_HERMES_API_KEY` wajib; `GET /v1/models`, `POST
  /v1/chat/completions` model `hermes-agent`, timeout
  900 detik; prompt dibungkus instruksi jujur; key hanya
  di memori, tidak pernah di-log). Runner API dengan
  token `PAWS_RUNNER_TOKEN` (Bearer, constant-time;
  tanpa token 503): `GET /api/runner/queue`, `GET
  /api/runner/status`, `POST /api/runner/heartbeat`,
  `claim`, `report`, `progress`, `hermes-toggle` (sesi
  Paws saja). Watcher `watch_hermes`: hanya bila
  terkonfigurasi DAN Arya menyalakan dari Settings
  (default MATI); probe `GET /v1/models` tiap tick,
  claim antrean Hermes tertua, satu run dalam
  penerbangan di background task, lease diperbarui tiap
  tick, batalkan lewat `PAWS_HERMES_MAX_RUN_SECS`
  (default 3600). SSE kinds `runner.claimed` /
  `runner.progress` / `runner.reported` (KINDS 18 jadi
  21).
- `paws-app`: Settings kartu "Agent Runner" (status
  nyata kedua runner + task/error terakhir + tombol
  Mulai/Berhenti eksekutor Hermes yang benar-benar
  menghidupkan/mematikan watcher; tanpa token "Belum
  dikonfigurasi", bukan status palsu). Delegasikan:
  pemilih runner (Otomatis / mus / Hermes (Meow)).
- Tests: `cargo test --workspace` green, 113 passed, 0
  failed (app 1, core 62, server 42, sqlite 8).
  `cargo check --workspace --all-targets` clean, zero
  warnings (host + wasm). `cargo build --release
  -p paws-server` exit 0, `trunk build --release` exit
  0. Playwright `verify/paws-p13-verify.py` (scratch DB
  + port 8185, mock Hermes `verify/mock-hermes.py` di
  127.0.0.1:8898 dengan key PALSU, token runner tes,
  satu restart di tengah) 61/61, zero page/console
  errors: 503 tanpa token, mus claim + card live SSE +
  report + persist setelah restart, Hermes Start +
  delegate = task Done + pesan Meow + mock menerima
  satu chat call dengan prompt task + instruksi jujur,
  claim kedua 409 `already_claimed`, report bukan
  pemilik 403, failed = requeue, lease 5 detik habis =
  requeue.
- Still open (Phase 13 remainder): pengecekan berkala
  mus via cron/hook (butuh persetujuan Arya; jangan
  klaim jalan); uji eksekutor Hermes melawan Hermes
  asli (butuh `API_SERVER_KEY` asli + Arya menyalakan
  dari Settings); on/off eksekutor tidak dipersist
  tiap restart; deploy Phase 13 butuh keputusan Arya.

## Verification Phase 04 (this sandbox, 21 Nov 2026)

- `cargo check --workspace --all-targets`: clean, zero warnings.
  `cargo check -p paws-app --target wasm32-unknown-unknown`:
  clean. `cargo test -p paws-core`: 17 passed, 0 failed.
  `trunk build --release`: exit 0; server on 127.0.0.1:3000 serves
  the new build (`/`, `/api/health`, `/agents`,
  `/agents/code-agent`, `/approvals`, `/routines`, `/skills`,
  `/delegate`, `/project/paws-rewrite/board`, all assets all HTTP
  200).
- Playwright (headless Chromium, 1280x800, 48 checks in
  `/tmp/paws_p4_verify.py`, screenshots in `verify/paws-p4-*.png`,
  6 read at full size): all 5 new agent profiles render with
  capabilities, tools, instructions, permissions, history, and
  reports; Code Agent shows the wizard pose. Ctrl+K "Ask an agent"
  opens `/delegate`; delegating "Tugas verifikasi P4" to QA Agent
  confirms with a working badge and the task appears on the board
  with QA Agent as assignee; the drawer delegate picker assigns
  "Design empty state" to Code Agent. Approvals: badge 3, approve
  ap1 via the confirm modal (consequence shown) drops the badge to
  2 and the pending list to 2, Urungkan restores 3/3, rejecting
  ap2 drops it to 2. Routines: r5 toggles Nonaktif to Aktif,
  search filters, 0-result state with "Hapus filter". Skills &
  Memory: mem3 goes Belum ditinjau to Ditinjau. "Beri tugas"
  preselects the agent on `/delegate`; a permission toggle
  persists across SPA navigation. Zero console errors and zero
  page errors.
- Found and fixed during verification: keyed `For` rows kept
  stale values on in-place store changes (routine toggle, memory
  review), because the item view is only built for new keys; both
  rows now read the store reactively inside the item view. The
  first full run also showed one favicon 404; `paw.png` (verbatim
  Mochi crop) was the favicon then, and the re-run shows zero
  console errors. (21 Nov 2026: favicon is now
  `meowlabs-mark-ink.png`, sidebar mark `meowlabs-mark-paper.png`,
  see Logo note above; `paw.png` stays in assets unused.)
- NOT verified in this sandbox: rendering in a real (live)
  browser. The cloud browser cannot reach sandbox localhost and
  there is no public URL, so this is a sandbox precheck, never
  live proof. Also not checked: mobile layout of the new pages at
  390px (D1/D4 hit areas are CSS-only, unmeasured on a device);
  dark mode of the new pages (tokens exist, switch not wired,
  same as Phases 01-03).

## Verification Phase 05 (this sandbox, 21 Nov 2026)

- `cargo check --workspace --all-targets`: clean, zero warnings.
  `cargo check -p paws-app --target wasm32-unknown-unknown`:
  clean. `cargo test`: paws-core 18 passed, paws-server 5 passed
  (setup-then-login at handler level, HMAC tampering, session
  secret file round-trip incl. 0600 mode), paws-sqlite 3 passed
  (migrations on an empty file, seed counts, round-trip incl.
  checklist/comments/priority/delegation/routine/memory-review,
  reopen persists, counters survive, `replace_snapshot`
  round-trip). `trunk build --release`: exit 0.
  `cargo build --release -p paws-server`: exit 0.
- Curl smoke tests against a scratch DB: health 200,
  `needs_setup: true` on a fresh DB, `/api/state` and
  `/api/events` 401 without auth, unknown `/api/*` 404, setup
  200 + cookie, `/api/me` logged in as Arya, second setup 409,
  wrong login 401, right login (username "arya" lowercase) 200.
  A raw SSE stream (curl) receives `event: task.created` after
  a state push.
- Playwright (headless Chromium, 1280x800, 18 checks in
  `/tmp/paws_p5_verify.py`, screenshots in `verify/paws-p5-*.png`,
  7 read at full size): **18/18 passed.** Setup page on first
  run, setup logs in to the shell, SSE connected + Live
  indicator, logout shows the login page, wrong password
  rejected, right password logs in, task "Tugas verifikasi P5"
  created on the board, message "Pesan verifikasi P5 dari Arya"
  sent in room `paws-rewrite`, approval ap1 decided via
  Setujui + confirm modal, SSE event observed after mutations
  (`{"kind":"approval.decided","id":"ap1",...}` in
  `window.__paws_sse_last`), server restarts, still logged in
  after restart, and the task, the message, and the approval
  decision all survive the restart (persistence proof). Zero
  page errors; zero console errors apart from two expected
  test artifacts (the 401 from the deliberate wrong-password
  attempt, and the chunked-encoding error when the restart
  step kills the server mid-SSE-stream), which the script
  filters by exact string.
- Found and fixed during verification: the three items listed
  in "What Phase 05 added" (palette context collision, named
  SSE events, `replace_snapshot` persist ordering), plus the
  five stale "lost on reload" copy lines. The server log also
  proves the broadcast path (`SSE broadcast task.created to 1
  receivers`).
- NOT verified in this sandbox: rendering in a real (live)
  browser (same sandbox-localhost limitation as Phase 04).
  The default `./data/paws.db` was never created during
  verification (all checks used a scratch DB), so the true
  first-run setup is preserved.

## Verification Phase 06 (this sandbox, 21 Nov 2026)

- `cargo check --workspace --all-targets`: clean, zero
  warnings. `cargo check -p paws-app --target
  wasm32-unknown-unknown`: clean. `cargo test -p paws-core -p
  paws-server -p paws-sqlite`: core 22 passed (email mapping
  from real IRIS JSON, email-to-task, record_emails dedup +
  one notification per new message), server 9 passed
  (IRIS config parsing incl. trailing-slash strip, status
  shape), sqlite 4 passed (migration 010, email + related_email
  round-trip, reopen persists). Note: plain `cargo test` for
  the whole workspace was abandoned after 9 minutes stuck
  compiling the paws-app host test binary (Leptos host build;
  that crate has no tests). The three test-bearing crates were
  run together instead, same coverage.
  `trunk build --release`: exit 0. `cargo build --release -p
  paws-server`: exit 0.
- Found and fixed during verification (21 Nov 2026): the new
  mail routes used axum 0.7 path syntax (`/api/mail/messages/:id`)
  but the workspace pins axum 0.8.9, which panics at router
  build; the server refused to boot at all (health 000) until
  the two routes became `{id}`. `cargo check` and `cargo test`
  did not catch it: the panic is at runtime router
  construction, not compile time. After the fix: health 200,
  `needs_setup: true`, unauthenticated `/api/mail/status` 401,
  server log confirms "IRIS mail not configured".
- Playwright (headless Chromium, 1280x800, 16 checks in
  `verify/paws-p6-verify.py`, screenshots in `verify/paws-p6-*.png`,
  3 read at full size): **16/16 passed.** Setup page on a
  fresh scratch DB, setup logs in to the shell, `/mail` renders
  the "IRIS belum dikonfigurasi" panel naming all three env vars
  plus the Turnstile note, compose is gated by design (no
  "Tulis email" button or inputs while unconfigured), sidebar
  Mail item present, Settings shows IRIS "Belum dikonfigurasi"
  and Sebarin/Zapsend "Nanti", `/api/mail/status` 200 with
  `configured: false`, `/api/mail/messages` 503 with the
  "IRIS belum dikonfigurasi" error. Zero page errors; zero
  console errors.
- NOT verified in this sandbox: any live IRIS call (no mailbox
  credential supplied; plus the Turnstile blocker), so inbox
  list/read, send, and email-to-task in the browser are covered
  only by unit tests + the credential gate. Rendering in a real
  (live) browser is also unverified (same sandbox-localhost
  limitation as Phase 04/05). The default `./data/paws.db` was
  never created (all checks used a scratch DB), so the true
  first-run setup is preserved. The verify server on port 8177
  was stopped after the run.

## Verification Phase 07 (this sandbox, 22 Nov 2026)

- `cargo check --workspace --all-targets`: clean, zero
  warnings. `cargo check -p paws-app --target
  wasm32-unknown-unknown`: clean. `cargo test -p paws-core -p
  paws-server -p paws-sqlite`: core 27 passed (draft-to-approval
  mapping, accounts/schedule locked after approval,
  message-to-social-draft, undo refusal, status mapping incl.
  unknown status kept), server 15 passed (Sebarin config
  parsing incl. trailing-slash strip, error-detail extraction
  from all three Sebarin error shapes, parse of recorded
  accounts/create/post payloads incl. a failed target "token
  salah"), sqlite 5 passed (migration 011, social round-trip
  incl. approval decision + notification persistence, reopen
  persists, next id does not restart). `trunk build --release`:
  exit 0 (3m 55s). `cargo build --release -p paws-server`:
  exit 0 (1m 04s).
- Found and fixed during verification (22 Nov 2026): (1) the
  social watcher and cancel handler moved `String`s into
  `spawn_blocking` closures and then used them again (E0382 /
  E0597); fixed by cloning owned values up front; (2) the new
  `message_to_social_draft` and `set_social_schedule` trait
  methods were missing from the plan's core surface and had to
  be added (trait + MemoryStore + SqliteStore delegation);
  (3) `Show` children must be `Fn`, so values cannot be moved
  into handlers inside them: the draft-card Shows became
  `.then(|| view! {...})` (FnOnce), the pattern room.rs already
  uses; (4) one Playwright check asserted the approved draft's
  title was gone from the approvals page, but decided items stay
  in the history below: the check now asserts the pending count
  4 -> 3 instead.
- Playwright (headless Chromium, 1280x800, 28 checks in
  `verify/paws-p7-verify.py`, screenshots in `verify/paws-p7-*.png`,
  4 read at full size): **28/28 passed.** Setup page on a fresh
  scratch DB, setup logs in, SSE connected, `/social` renders
  the "Belum dikonfigurasi" panel naming `SEBARIN_API_KEY` plus
  the gate note, composer creates draft sp1 ("Menunggu
  persetujuan", "Lihat di Persetujuan"), sidebar Sosial item,
  /approvals shows the linked `ap-social-sp1` item ("Publikasikan
  ke akun belum dipilih") and the modal consequence ("Draft sp1
  akan dikirim ke Sebarin dan dipublikasikan..."), approving
  drops the pending count 4 -> 3 and an SSE event is observed,
  sp1 flips to "Disetujui" and STAYS Disetujui (no Sebarin key,
  so the watcher must not create it: the gate proof), Room
  "Jadikan draft sosial" creates sp2, Settings shows Sebarin
  "Belum dikonfigurasi" live and Zapsend "Nanti",
  `/api/social/status` 200 with `configured: false`,
  `/api/social/accounts` 503 with the "Sebarin belum
  dikonfigurasi" error. Zero page errors; zero console errors
  (apart from the two expected 503s). Server log: zero
  error/warn/panic lines.
- Persistence proof: the scratch DB holds sp1 Approved +
  ap-social-sp1 Approved and sp2 Draft + ap-social-sp2 Pending
  after the run (read directly from SQLite).
- NOT verified in this sandbox: any live Sebarin call (no API
  key supplied; plus Sebarin's own prod Discord accounts hold
  invalid webhooks and there is no Telegram account, so the
  first keyed publish would fail at the Sebarin worker). The
  create-in-Sebarin, status read-back, and server cancel paths
  are covered only by unit tests against recorded Sebarin
  payloads + the credential/config gates. Rendering in a real
  (live) browser is also unverified (same sandbox-localhost
  limitation as Phase 04/05/06). The default `./data/paws.db` was
  never created (all checks used a scratch DB), so the true
  first-run setup is preserved. The verify server on port 8178
  was stopped after the run.

## Stack

- Frontend: Leptos 0.8 (pinned 0.8.23 in `Cargo.lock`), leptos_router
  0.8 (pinned 0.8.17), client-side rendering. Built with Trunk 0.22.2.
- Backend: Axum 0.8 (pinned 0.8.9) on Tokio. Health endpoint plus a
  small static-file handler with SPA fallback (client-side routes
  answer 200, missing assets still 404). No database.
- Rust: stable 1.100.0 in this sandbox, wasm32-unknown-unknown target.
  `rust-toolchain.toml` pins channel stable plus the wasm target.

## Choices the docs left open, and what this scaffold picked

- Frontend framework: the TRD left Leptos, Dioxus, or Yew undecided.
  Arya picked Leptos on 21 Nov 2026, so this scaffold uses Leptos.
  If he corrects that pick, the `paws-app` crate is the part to redo.
- Backend framework: the TRD leaves the backend shape undecided. This
  scaffold uses Axum as the standard Leptos pairing, serving the app
  plus a JSON health endpoint. This is a scaffold choice Arya can
  correct; nothing in Phase 01 depends on it beyond static serving.
- Rendering: client-side rendering only. SSR and hydration are still
  open questions in the TRD (question 12). When SSR is decided,
  `cargo-leptos` can replace Trunk as the build tool; the app crate is
  structured so that change stays local to the build setup.
- API shape, auth, realtime protocol, and database are all still open
  per the TRD. This scaffold picks none of them. There is no DB code,
  no migrations, and no auth code here.

## What Phase 21 added: Slack shell + agent connections (30 Nov 2026)

Full audit: `docs/PHASE21-AUDIT.md`. `SNAPSHOT_VERSION` is now 3 (was 2).
Fase A domain + migration + store, Fase B server, Fase C frontend,
Fase D full verification (cargo check host+wasm 0 warning, cargo test
240 passed 0 failed, trunk wasm sha `da5aa98b...`, Playwright
`verify/paws-p21-verify.py` 57/57, regression p14 40/40, p15 66/66,
p16 88/88, p17 47/47, p18 41/41, p20 43/43 after migrating the old
verify scripts from `/` to `/dashboard`). NOT deployed, NOT pushed;
deploy needs Arya's tap (Phase 13-20 pattern: Telegram-stripped copy,
tarball, PR).

- `paws-core`: new `src/phase21.rs` — `ExternalAgentId` (11 builtin
  slugs or `custom:<slug>`), `AgentConnection` (kind Builtin/Custom,
  `cli_command`/`acp_endpoint`/`default_model` all `Option`, status
  Connected/Working/Idle/NotLoggedIn/Unknown, `last_checked`),
  `AgentThread` (`agent/<slug>-<thread-id>` branch, `worktree_path` `Option`,
  `turn_count`, `max_turns` 5, `ApprovalMode` AskFirst/Bypass),
  `ThreadTurn` (PendingReview/Approved/Rejected, diff numbers +
  base/head commit), `ThreadHandoff` (recorded inline on the
  thread, no fourth table). Pure functions: `validate_custom_agent`
  (name non-blank, slug `[a-z0-9-]+` not builtin, CLI one token
  without shell metacharacters OR http(s) endpoint), `thread_branch`,
  `can_ship` (AskFirst: at least one turn, all Approved; Bypass:
  open). Seed: 11 builtin connections, all NotLoggedIn; only Cursor
  ("Auto") and Muse Code ("Muse Spark 1.2") seed a model, only
  claude/codex/cursor/opencode/kiro/pi seed a CLI command.
  Snapshot gains `agent_connections`, `agent_threads`,
  `thread_turns`, `next_thread_num`; `merge_server_created`
  unions all three by id (server copy wins), `next_thread_num`
  takes the max. The static `Agent` (6 internal specialists) is
  untouched: external agents are a separate owned collection.
- `paws-sqlite`: migration `022_phase21_agent_threads.sql`
  (tables `agent_connections`, `agent_threads`, `thread_turns`,
  additive-only); `COUNTER_KEYS` gains `next_thread_num`.
- `WorkspaceStore` gains the Phase 21 methods; `MemoryStore`,
  `SqliteStore`, and `ServerStore` (via `with_store`) all serve
  them.
- Fase B server: `crates/paws-server/src/agent21.rs` (probe + ACP
  handshake test, never `session/prompt` during test) and
  `worktree.rs` (git worktree/diff via CLI), 13 endpoints in main.rs
  (`/api/agents/connections` + `:id/test|delete`, `/api/threads` +
  `:id`, `:id/handoff`, `:id/mode`, `:id/diff`, `:id/turns/:n/approve|
  reject`, `:id/ship`), SSE kinds `agent.connected`, `thread.updated`,
  `diff.ready`, `approval.mode` (KINDS 25 -> 29). Ship is gated by
  `can_ship_thread`; missing/unlogged `gh` answers 503, never a fake
  PR. Branch per thread (`agent/<slug>-<id>`, diputuskan Arya 30 Nov
  2026): dua thread satu agent punya branch + worktree sendiri dan
  bisa jalan paralel.
- Fase C frontend: `/` = SlackShell (default, 3-column Discord-dark
  scope `[data-shell="slack"]`), `/dashboard` = Dashboard (moved),
  `/majelis` = Majelis variant of the same shell,
  `/agents/connections` (11 builtin cards + add card at cell 12,
  custom cards from cell 13, honest NotLoggedIn pills, only verified
  model names) + `/agents/connections/new` (custom ACP form with
  test-then-save), `/threads/:id/diff` (per-turn + cumulative tabs,
  Approve/Reject writing the same `ap-thread-<thread>-<turn>`
  Approvals item, ship steps inactive until Approve, AskFirst/Bypass
  ModePicker mirrored in Room and on mobile 390px). 10 logo PNGs
  copied verbatim from `figcraft/logos-v22/` to
  `crates/paws-app/assets/logos/` (sha256 in the audit).

## What Phase 22 added: real agent turn execution (30 Nov 2026)

Full audit: `docs/PHASE22-AUDIT.md`. `SNAPSHOT_VERSION` is now 4 (was 3).
`POST /api/threads/{id}/turns` runs the connected agent CLI over ACP
(`session/new` then `session/prompt`) inside the thread's worktree,
streams progress to the UI via SSE (`turn.started`, `turn.progress`,
`turn.failed`, `diff.ready`; KINDS 29 -> 32), then records the turn
as PendingReview with a real `git diff` and opens the same approval
gate as Phase 21. One running turn per thread (`AgentThread.running_turn`,
memory-only, never inherited across restarts); prompts stored verbatim
(`ThreadTurn.prompt`, migration `023_phase22_turn_prompt.sql`,
max 20,000 chars, over-long is 400). Only Connected agents run
(409 otherwise); agent JSON-RPC errors are 502, hangs are 504 with a
clean kill and no turn recorded (`PAWS_TURN_TIMEOUT_SECS`, default
600). Tool-call permission is refused by default; `fs/*` requests
are confined to the worktree. The agent process runs as the same OS
user as the server (no real sandboxing yet, documented honestly).
Frontend: a "TURN BARU" block on `/threads/:id/diff` (prompt textarea,
run button, live progress via a `TurnProgress` context signal),
prompt shown on the selected turn, a "Turn N berjalan" pill in the
thread strip. Verified against a local fake ACP agent (the sandbox
has no Claude Code/Codex logins): `cargo test --workspace` 251 passed
0 failed (was 240), Playwright `verify/paws-p22-verify.py` 27/27,
regression p21 58/58 after restoring one lost handoff sub-text
(see audit). Execution against REAL agents is still unverified and
needs an agent login on the VPS. NOT deployed, NOT pushed; deploy
needs Arya's tap.

## How to run

Prerequisites: Rust stable with the wasm32-unknown-unknown target,
and Trunk (`cargo install trunk` or a prebuilt binary in
`~/.cargo/bin`).

```sh
# From this directory. Builds the frontend, then serves it on port 3000.
./scripts/build.sh
# Or pick a port:
./scripts/build.sh 8081
```

Then open http://127.0.0.1:3000 and check `/api/health`.

```sh
# Dev loop instead: Trunk serves with rebuild on change on port 8080.
./scripts/dev.sh
```

Manual equivalent:

```sh
trunk build --release
PAWS_PORT=3000 cargo run --release -p paws-server
```

The server reads `PAWS_DIST_DIR` (default `dist`, relative to the
working directory) and `PAWS_PORT` (default 3000), and binds
127.0.0.1 only.

## Verification (this sandbox, 21 Nov 2026)

Phase 01 (from the scaffold report, re-verified after Phase 02):

- `cargo check --workspace --all-targets`: clean, zero warnings
  (after a cleanup of dead helpers in `data.rs`).
- `cargo check -p paws-app --target wasm32-unknown-unknown`: clean.
- `cargo test -p paws-core`: 6 passed, 0 failed.
- `trunk build --release`: exit 0, `dist/` holds index.html, the WASM
  bundle, CSS, and `assets/` with all 6 Mochi PNGs.
- Server on 127.0.0.1:3000, `curl` checks: `/`, `/api/health`,
  `/project/paws-rewrite/board`, `/project/paws-rewrite/room/paws-rewrite`,
  `/project/paws-rewrite/notes`, `/project/paws-rewrite`, `/agents`
  all HTTP 200; `/assets/working.png` HTTP 200.

Phase 02 (headless Chromium via Python Playwright, 1280x800,
screenshots in `verify/paws-p2-*.png`, each read at default zoom):

- Board kanban renders 4 columns x 3 tasks, readable. Dragging
  "Implement global search" from Todo to In Progress changed the
  counts to Todo 2 / In Progress 4 in the DOM and on screen. List view
  shows the same tasks as rows. Task drawer opens on card click with
  title, status, priority, assignee, due, description, checklist,
  comments, relations. A comment added in the drawer appeared. New
  Task created "Task verifikasi P2" and it appeared in Todo.
- Room renders messages with AGENT badges and highlighted @mentions.
  A sent message appeared immediately. "Jadikan task" showed the
  green "Task dibuat di Board" confirmation with a "Lihat di Board"
  link, and the board then showed the converted task.
- Notes list renders all 6 documents; search "frontend" kept only
  "Riset stack frontend". The Arsitektur Paws reader renders Markdown,
  marks dead links "(belum ada)", and shows Backlinks (3): Riset stack
  frontend, Spesifikasi room dan presence, Panduan kontributor.
- Project overview renders rooms, board summary, documents, agents,
  activity from the store. Agents page shows all 6 Mochi pose images
  from `/assets/` in the cards, with color stripes and badges intact.
- No console errors and no page errors on any checked page.

Phase 03 (headless Chromium via Python Playwright, 1280x800,
screenshots in `verify/paws-p3-*.png`, each read at default zoom;
coordinator verification, 21 Nov 2026):

- `cargo check --workspace --all-targets`: clean, zero warnings.
  `cargo check -p paws-app --target wasm32-unknown-unknown`: clean.
  `cargo test -p paws-core`: 13 passed, 0 failed.
  `trunk build --release`: exit 0; server on 127.0.0.1:3000 serves
  the new build (`/`, `/api/health`, `/agents`,
  `/project/paws-rewrite/board` all HTTP 200).
- Palette: Ctrl+K opens it (TERAKHIR, CREATE, HALAMAN all render),
  Esc closes it. Typing "frontend" shows grouped hits (Dokumen "Riset
  stack frontend", Pesan with highlighted @mentions). Typing a task
  title ("Task verifikasi P3") keeps "New task" visible (fixed during
  verification, see above); clicking it creates the task and navigates
  to the board, where the task appears.
- Notifications: bell badge starts at 3. Panel shows HARI INI (2
  rows) and KEMARIN (1 row) with warm unread rows and cyan dots.
  Clicking one row marks it read (badge 3 to 2) and navigates to its
  room. "Tandai semua dibaca" hides the badge (0 unread).
- Relations: linking "Design empty state" to "Arsitektur Paws" in the
  drawer shows the "Dokumen: Arsitektur Paws" chip; the document
  reader then lists the task under "Tugas terkait".
- No console errors and no page errors on any checked page.

NOT verified in this sandbox: rendering in a real (live) browser.
The cloud browser cannot reach sandbox localhost and there is no
public URL, so the live-browser check stays missing until the app has
one. Also not checked: Dashboard, Settings, NotFound after the Phase
02 changes (unchanged code, but not re-read); mobile layout of the
Phase 02 pages (only the Phase 01 dashboard was checked at 390px);
touch drag-and-drop (HTML5 mouse DnD only); the hamburger drawer
interaction on the Phase 02 pages.

## Phase 02 scope vs still open

In scope, done: shared in-memory store behind a trait; Board/List
one source + drag-and-drop + task drawer + New Task; Room chat with
threads, @mentions, working indicator, pin/save/convert-to-task;
Notes Markdown + wiki links + backlinks + search + create/edit;
Project overview from the store; Mochi poses in Agent Directory.

Still open (blocks or shapes Phase 03):

- Database: Postgres vs SQLite is still open per the TRD. No choice
  made here, no migrations, no DB code. Everything in Phase 02 is
  lost on reload.
- Realtime protocol: WebSocket, Server-Sent Events, or polling is
  undecided. Presence dots, typing indicators, and the activity stream
  are derived from the shared store or sample visuals, not live data.
- Auth: session, token, or another approach is undecided. There is no
  `/auth` route and no permission enforcement; the Settings toggles are
  static and save nothing.
- Mascot Mochi: poses are in Agent Directory only. Empty state and
  onboarding slots still need the hero/face crops from the sheet,
  verbatim only, never redrawn.
- Dark mode: tokens defined, switch not wired (IPD milestone 1.2).
  Needs the theme toggle plus a WCAG contrast re-check from token
  values before it ships.
- SSR vs client-side rendering, API shape, and the migration order
  from the live TypeScript app: all still open TRD questions.
- Backend framework: Axum is a scaffold choice, correctable by Arya.
- Global search, command palette, relations, and notifications are
  Phase 03, done 21 Nov 2026 (see above). Agent profiles,
  delegation, routines, and Persetujuan are Phase 04, not Phase 03.
  Disabled items in the sidebar are marked "Nanti" and
  point at their phase.

## File tree

```text
Cargo.toml, Cargo.lock, Trunk.toml, rust-toolchain.toml, .gitignore
README.md
STORE_CONTRACT.md     # store API handoff for page workers
scripts/
  build.sh        # trunk build --release, then run the server
  dev.sh          # trunk serve (port 8080)
verify/
  paws-p2-*.png   # Phase 02 Playwright screenshots
  paws-p3-*.png   # Phase 03 Playwright screenshots
crates/
  paws-core/src/
    lib.rs                # shared domain types + WorkspaceStore trait + MemoryStore
    seed.rs               # FigCraft seed data (single source of truth)
  paws-app/
    Cargo.toml, index.html, style.css
    assets/               # Mochi pose PNGs, verbatim from ../figcraft/mascot/
    src/lib.rs                # WASM entry point
    src/app.rs                # shell + routes + store context + palette signal
    src/components.rs         # sidebar, topbar, avatar, badge, icon
    src/palette.rs            # command palette + global search UI
    src/notifications.rs      # NotificationsBell + panel
    src/markdown.rs           # shared Markdown rendering helpers
    src/data.rs               # dashboard-only UI sample data
    src/icons.rs              # Lucide 0.545.0 inline SVGs
    src/pages/                # one module per page
      dashboard.rs, project.rs, room.rs, board.rs, notes.rs,
      agents.rs, settings.rs, notfound.rs, mod.rs
  paws-server/src/main.rs     # Axum: /api/health + static dist + SPA fallback
```
