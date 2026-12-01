# Paws Store Contract, Phase 02 Foundation

This is the handoff for Phase 02 page workers. It documents the exact
public API you must use. Do not invent a second store, do not read the
seed constants directly from pages, and do not bypass the trait.

## Status

- Persistence is in-memory only. Every mutation lives in the browser
  session and is lost on reload. The database decision (Postgres vs
  SQLite) is still open, Arya is undecided. No database was picked, no
  migrations were written, no auth was added. When the DB lands, it
  replaces `MemoryStore` behind the same `WorkspaceStore` trait.
- The store is provided once, in `crates/paws-app/src/app.rs`, and is
  shared by every page. Pages render the same Phase 01 output for now;
  the store is the shared state you build the Phase 02 features on.

## Owned vs borrowed rule

Any field a user can create or edit is an owned `String`, so the store
can hold values created at runtime (new tasks, comments, messages,
edited titles and descriptions). Only truly static seed data stays
borrowed (`&'static str`): `Member`, `Agent`, `Project`, and `Room`
are fixed FigCraft seed records in Phase 02 and are never created or
edited by users yet.

- Fully owned (`String` ids and text): `Task`, `Message`, `Document`,
  plus `ChecklistItem` and `TaskComment`.
- Still borrowed (`&'static str`): `Member`, `Agent`, `Project`,
  `Room`. When `Project` or `Room` gain user creation (Phase 03 quick
  create), they switch to owned `String` the same way.
- Consequence for Leptos code: `For` keys over owned ids need
  `.clone()` (`key=|t| t.id.clone()`), because `String` is not `Copy`
  like the old `&'static str` ids. `Avatar` and `Badge` now take owned
  `String` props via `#[prop(into)]`, so both literals and store
  values work; `Icon` still takes `&'static str` (icon names are
  static).

## Getting the store in a page

`App` provides `RwSignal<MemoryStore>` as context. In any page:

```rust
use leptos::prelude::*;
use paws_core::{MemoryStore, WorkspaceStore};

let store = use_context::<RwSignal<MemoryStore>>().expect("store context");
```

Importing the `WorkspaceStore` trait is required: the methods below
are trait methods, and calls like `store.update(|s| s.move_task(..))`
do not resolve without it.

## Reading (reactive)

Reads return owned clones, never references into the store, so a page
can hold the value without borrowing the store. Read inside a closure
so Leptos tracks the signal and re-renders on mutation:

```rust
// Board column, re-renders when any task changes.
let tasks = move || store.with(|s| s.tasks_by_status(TaskStatus::Todo));
// Single value.
let project = move || store.with(|s| s.project("paws-rewrite"));
```

Do not call `store.get()` (clones the whole store) in a render loop;
use `store.with(|s| ...)` and return only what the view needs.

## Mutating (this is what triggers re-render)

Mutate only through `store.update(...)`. The `update` call notifies
every subscriber, so all pages reading that data re-render:

```rust
store.update(|s| s.move_task("t1", TaskStatus::Done));
store.update(|s| { s.add_comment("t1", "Arya", "Setuju."); });
```

Never mutate a cloned value and expect the UI to change: `let mut
t = store.with(|s| s.task("t1").unwrap()); t.status = ...` changes
only your local clone. Never hold the store in a page-local signal;
there is exactly one store, the context one.

## The trait

`paws_core::WorkspaceStore`, implemented by `paws_core::MemoryStore`.
Mutations return `true` (or `Some`) when the target id existed,
`false` (or `None`) when it did not. Check the return when the id
comes from user input or a URL param.

### Reads

```rust
fn projects(&self) -> Vec<Project>;
fn project(&self, id: &str) -> Option<Project>;
fn rooms(&self) -> Vec<Room>;
fn rooms_for_project(&self, project_id: &str) -> Vec<Room>;
fn room(&self, id: &str) -> Option<Room>;
fn tasks(&self) -> Vec<Task>;
fn tasks_for_project(&self, project_id: &str) -> Vec<Task>;
fn tasks_by_status(&self, status: TaskStatus) -> Vec<Task>;
fn task(&self, id: &str) -> Option<Task>;
fn documents(&self) -> Vec<Document>;
fn document(&self, id: &str) -> Option<Document>;
fn messages_for_room(&self, room_id: &str) -> Vec<Message>;
fn message(&self, id: &str) -> Option<Message>;
fn members(&self) -> Vec<Member>;
fn agents(&self) -> Vec<Agent>;
```

### Task mutations

```rust
fn move_task(&mut self, id: &str, new_status: TaskStatus) -> bool;
fn add_task(&mut self, project_id: &str, title: &str) -> String;
fn update_task(&mut self, id: &str, patch: TaskUpdate) -> bool;
fn add_checklist_item(&mut self, task_id: &str, text: &str) -> Option<String>;
fn toggle_checklist(&mut self, task_id: &str, item_id: &str) -> bool;
fn add_comment(&mut self, task_id: &str, author: &str, text: &str) -> Option<String>;
```

- `add_task` creates a task with status `Todo`, priority `Medium`,
  tag `"Task"`, empty description, checklist, comments, and relations,
  and no assignee or due date. Fill the rest with `update_task`.
  Returns the new id: `t13`, `t14`, and so on.
- `update_task` takes a `TaskUpdate` struct. Every field is
  `Option`: `None` means leave unchanged.

```rust
pub struct TaskUpdate {
    pub title: Option<String>,
    pub description: Option<String>,
    pub priority: Option<Priority>,
    pub due: Option<String>,
    pub assignee: Option<String>,
}
// Example: change only the priority.
store.update(|s| s.update_task("t1", TaskUpdate {
    priority: Some(Priority::High),
    ..Default::default()
}));
```

- `add_checklist_item` returns the new item id (`cl1`, `cl2`, ...),
  or `None` when the task does not exist. New items start unchecked.
- `add_comment` returns the new comment id (`c1`, `c2`, ...), or
  `None` when the task does not exist. New comments get time
  `"baru saja"` until real timestamps exist.

### Message mutations

```rust
fn add_message(
    &mut self,
    room_id: &str,
    sender: &str,
    text: &str,
    reply_to: Option<&str>,
) -> String;
fn pin_message(&mut self, id: &str, pinned: bool) -> bool;
fn save_message(&mut self, id: &str, saved: bool) -> bool;
fn message_to_task(&mut self, message_id: &str, project_id: &str) -> Option<String>;
```

- `add_message` returns the new id (`m4`, `m5`, ...). The sender
  color and agent flag are resolved from the members and agents seed
  data; unknown senders get color `#57534A` and `is_agent` false.
  `reply_to` is the id of the message being replied to, or `None` for
  a top-level message. New messages get time `"baru saja"`.
- `message_to_task` creates a board task from a room message. Title
  is the message text, first line only, truncated to 80 characters.
  Description is the full message text. `related_room` keeps the id
  of the room the message came from. Returns the new task id, or
  `None` when the message does not exist.

### Document queries

```rust
fn search_documents(&self, query: &str) -> Vec<Document>;
fn document_backlinks(&self, doc_id: &str) -> Vec<Document>;
```

- `search_documents` is a case-insensitive substring search over
  title, body, tag, and owner. An empty or blank query returns all
  documents.
- `document_backlinks` returns the documents whose body contains a
  `[[Title]]` wiki link to the document with the given id. The link
  matches on the target document title, not its id. Unknown id
  returns an empty vec.

### Document mutations

```rust
fn add_document(&mut self, project_id: &str, title: &str) -> String;
fn update_document(&mut self, id: &str, body: &str) -> bool;
```

- `add_document` creates a document with status `"Draf"`, tag
  `"Catatan"`, owner `"Arya"`, empty body, and updated `"baru saja"`.
  Returns the new id: `d7`, `d8`, and so on.
- `update_document` replaces the document body and marks it updated
  `"baru saja"`. Returns `true` when the id existed, `false` when it
  did not. It edits the body only; the title is set at creation and
  has no update path yet.

## Types

```rust
pub enum Priority { Low, Medium, High, Urgent } // Default: Medium
impl Priority { pub fn label(&self) -> &'static str; }

pub struct ChecklistItem { pub id: String, pub text: String, pub done: bool }
pub struct TaskComment { pub id: String, pub author: String, pub text: String, pub time: String }

pub struct Task {
    pub id: String,
    pub project_id: String,
    pub title: String,
    pub tag: String,
    pub assignee: String,
    pub status: TaskStatus, // Todo, InProgress, Review, Done
    pub due: String,
    pub description: String, // Markdown
    pub priority: Priority,
    pub checklist: Vec<ChecklistItem>,
    pub comments: Vec<TaskComment>,
    pub related_doc: Option<String>,  // document id
    pub related_room: Option<String>, // room id
}

pub struct Message {
    pub id: String,
    pub room_id: String,
    pub sender: String,
    pub sender_color: String,
    pub is_agent: bool,
    pub text: String,
    pub time: String,
    pub reply_to: Option<String>, // message id
    pub pinned: bool,
    pub saved: bool,
}

pub struct Document {
    pub id: String,
    pub project_id: String,
    pub title: String,
    pub owner: String,
    pub updated: String,
    pub status: String,
    pub tag: String,
    pub body: String, // Markdown, may contain [[Document Title]] links
}
```

`Member`, `Agent`, `Project`, and `Room` are unchanged from Phase 01
(all `&'static str` fields). `TaskStatus::label()` and
`Priority::label()` return the display strings (`"Todo"`,
`"In Progress"`, `"Review"`, `"Done"`, `"Low"`, `"Medium"`,
`"High"`, `"Urgent"`).

## Seed data ids

Seed data lives in `crates/paws-core/src/seed.rs` and is the single
source of truth. `crates/paws-app/src/data.rs` only re-exports it.
Do not duplicate seed values in a page.

Projects: `paws-rewrite` (Paws Rewrite, Arya, 68%), `waras-fase-4`
(WARAS Fase 4, Arya, 42%), `zapsend` (ZapSend, mus, 21%).

Rooms: `paws-rewrite` and `roadmap-v1` in `paws-rewrite`;
`waras-umum` in `waras-fase-4`; `zapsend-umum` in `zapsend`.

Tasks, all in project `paws-rewrite` (they are drawn on its board):

| id | title | tag | assignee | status | due |
|----|-------|-----|----------|--------|-----|
| t1 | Implement global search | Feature | mus | Todo | Nov 26 |
| t2 | Design empty state | Design | Arya | Todo | Nov 25 |
| t3 | Integrasi dengan GitHub | Integration | Meow | Todo | Nov 28 |
| t4 | Perbaiki mobile layout | UI | Arya | InProgress | Nov 24 |
| t5 | Optimasi performa board | Performance | mus | InProgress | Nov 25 |
| t6 | Update dokumentasi API | Docs | Meow | InProgress | Nov 26 |
| t7 | Finalisasi desain dashboard | Design | Arya | Review | Nov 24 |
| t8 | Testing fitur agent | QA | QA Agent | Review | Nov 25 |
| t9 | Update icon system | UI | Meow | Review | Nov 24 |
| t10 | Setup CI/CD | DevOps | mus | Done | Nov 20 |
| t11 | Refactor state management | Refactor | Code Agent | Done | Nov 21 |
| t12 | Update branding | Design | Arya | Done | Nov 19 |

All seed tasks have empty `description` (the FigCraft frames show
none, so none was invented), priority `Medium`, and empty checklist,
comments, and relations.

Messages, all in room `paws-rewrite`: `m1` (Arya, 14:20, about not
copying Nether code), `m2` (mus, agent, 14:22), `m3` (Meow, agent,
14:31, frontend stack research 3 of 5). All have `reply_to` None,
`pinned` false, `saved` false.

Documents, all in project `paws-rewrite`:

| id | title | owner | updated | status | tag |
|----|-------|-------|---------|--------|-----|
| d1 | Arsitektur Paws | Arya | 21 Nov 2026 | Selesai | Arsitektur |
| d2 | Riset stack frontend | mus | 21 Nov 2026 | Selesai | Riset |
| d3 | Daftar putar rilis | Arya | 20 Nov 2026 | Draf | Rilis |
| d4 | Spesifikasi room dan presence | mus | 20 Nov 2026 | Selesai | Spesifikasi |
| d5 | Panduan kontributor | Meow | 19 Nov 2026 | Selesai | Panduan |
| d6 | Catatan rapat | Arya | 19 Nov 2026 | Draf | Rapat |

Document bodies are the short texts from the Notes page preview.
Bodies with wiki links: d1 links `[[Paws Lama]]`, `[[Switch]]`,
`[[Nether]]`; d2, d4, and d5 link `[[Arsitektur Paws]]`. So
`document_backlinks("d1")` returns d2, d4, d5 in that order.

Members: `arya` (Arya, Founder, #B45309, Online), `mus` (mus, Agent,
#0B7285, Working), `meow` (Meow, Agent, #C84870, Away).

Agents: `task-agent`, `research-agent`, `code-agent`,
`knowledge-agent`, `pm-agent`, `qa-agent` (Task, Research, Code,
Knowledge, Project Manager, QA).

## Page modules (for parallel work)

`crates/paws-app/src/pages.rs` is split into one module per page
under `crates/paws-app/src/pages/`, re-exported from `mod.rs`:

| file | component |
|------|-----------|
| `dashboard.rs` | `Dashboard` (`/`) |
| `project.rs` | `ProjectPage` (`/project/:id`) |
| `room.rs` | `RoomPage` (`/project/:id/room/:room`) |
| `board.rs` | `BoardPage` (`/project/:id/board`) |
| `notes.rs` | `NotesPage` (`/project/:id/notes`) |
| `agents.rs` | `AgentsPage` (`/agents`) |
| `settings.rs` | `SettingsPage` (`/settings`) |
| `notfound.rs` | `NotFound` (fallback) |

Work in your own page file. Shared pieces live in
`components.rs` (Sidebar, Topbar, Avatar, Badge, Icon, PageHeader,
PhaseNote) and `data.rs` (dashboard-only sample data: KPI,
Continue Working, My Focus, Activity). `lib.rs` still says
`mod pages;`, now resolving to the `pages/` directory.

## Phase 03 additions

Phase 03 adds command palette CREATE, global search, relations,
and notifications to the store. Everything in Phase 02 still
applies. No database was picked, no auth was added.

### Owned Project and Room

`Project` and `Room` are now fully owned (`String` ids and text),
because Phase 03 quick create makes them at runtime. This replaces
the Phase 02 rule that kept them borrowed as fixed seed records.

```rust
pub struct Project {
    pub id: String,
    pub name: String,
    pub owner: String,
    pub status: String,
    pub progress: u8,
    pub todo: u32,
    pub done: u32,
    pub rooms: u32,
}

pub struct Room {
    pub id: String,
    pub project_id: String,
    pub name: String,
}
```

Seed values are identical, only the construction changed:
`seed::PROJECTS` and `seed::ROOMS` are now `LazyLock<Vec<...>>`
(the same shape as `TASKS`, `MESSAGES`, and `DOCUMENTS`), built
with `String` fields. `MemoryStore::new()` clones them as before.
`crates/paws-app/src/data.rs` still re-exports `PROJECTS` and
`ROOMS`, but its `rooms_for_project` now returns `Vec<Room>`
(owned clones) instead of `Vec<&'static Room>`.

Consequence for Leptos code: `For` keys over project and room ids
need `.clone()` (`key=|p| p.id.clone()`), the same as tasks,
documents, and messages already did. `project.id` and `room.id`
are `String` now, so pass `&room.id` where a `&str` is expected.

### Project and room creation, relations

```rust
fn add_project(&mut self, name: &str) -> String;
fn add_room(&mut self, project_id: &str, name: &str) -> String;
fn tasks_linked_to_document(&self, doc_id: &str) -> Vec<Task>;
```

- `add_project` creates a project owned by `"Arya"`, status
  `"Aktif"`, progress 0, todo 0, done 0, rooms 0. Returns the new
  id: `p4`, `p5`, and so on. Seed project ids are slug strings
  (`paws-rewrite`, `waras-fase-4`, `zapsend`), so the numeric ids
  cannot collide.
- `add_room` creates a room in a project. Returns the new id:
  `room-5`, `room-6`, and so on. Seed room ids are slug strings,
  so these cannot collide either. Returns an empty string when the
  project does not exist, and creates nothing in that case.
- `tasks_linked_to_document` returns the tasks whose `related_doc`
  is `Some(doc_id)`, in board order. Unknown id returns an empty vec.

`TaskUpdate` gains two doubly optional relation fields. `None`
leaves the relation unchanged, `Some(None)` clears it, and
`Some(Some(id))` sets it:

```rust
pub struct TaskUpdate {
    pub title: Option<String>,
    pub description: Option<String>,
    pub priority: Option<Priority>,
    pub due: Option<String>,
    pub assignee: Option<String>,
    pub related_doc: Option<Option<String>>,
    pub related_room: Option<Option<String>>,
}
```

`Default` still works: an empty patch changes nothing.

### Notifications

```rust
pub enum NotificationKind { Mention, TaskAssigned, TaskCompleted, TaskMoved, RoomInvite }
pub enum NotificationTarget { Task(String), Document(String), Room(String), Page(String) }

pub struct Notification {
    pub id: String,
    pub kind: NotificationKind,
    pub title: String,
    pub body: String,
    pub target: NotificationTarget,
    pub read: bool,
    pub group: &'static str,
}
```

```rust
fn notifications(&self) -> Vec<Notification>;
fn unread_count(&self) -> usize;
fn mark_notification_read(&mut self, id: &str) -> bool;
fn mark_all_notifications_read(&mut self);
```

- `mark_notification_read` returns `true` when the id existed,
  `false` otherwise. `mark_all_notifications_read` marks every
  notification read.
- `notifications()` returns them in creation order, seed first,
  then generated ones.

Seed: exactly 3 unread notifications, matching the FigCraft bell
badge of 3. Seed bodies are empty; the title carries the text.

| id | kind | title | target | group |
|----|------|-------|--------|-------|
| n1 | Mention | mus menyebut Anda di #paws-rewrite | Room `paws-rewrite` | Hari ini |
| n2 | TaskCompleted | Task Agent menyelesaikan 2 task | Page `/project/paws-rewrite/board` | Hari ini |
| n3 | TaskAssigned | Tugas baru untuk Anda: Design empty state | Task `t2` | Kemarin |

n3 points at task t2 because t2 ("Design empty state") is
assigned to Arya in the seed data. All three have `read` false.

Generated notifications, all unread, group `"Hari ini"`, ids
`n4`, `n5`, and so on via a counter:

- `add_message` whose text contains `"@Arya"` appends a Mention:
  title `"{sender} menyebut Anda di #{room_id}"`, body is the
  message text, target is the Room of the message.
- `move_task` to Done, where the task assignee is one of the six
  agent names and the task was not already Done, appends a
  TaskCompleted: title `"{assignee} menyelesaikan \"{task title}\""`,
  body is the task title, target is the Task. Moving a task owned
  by a human, or re-moving an already Done task, creates nothing.
- No notification is generated from `add_task` or from setting an
  assignee with `update_task`; the TaskAssigned path is covered by
  the seed n3. `TaskMoved` and `RoomInvite` kinds exist for later
  phases and are not generated yet.

### Global search

```rust
pub enum SearchKind { Task, Document, Room, Message, Agent, Member }
pub struct SearchHit { pub kind: SearchKind, pub id: String, pub title: String, pub subtitle: String }
```

```rust
fn global_search(&self, query: &str) -> Vec<SearchHit>;
```

- Case-insensitive substring match only, no fuzzy subsequence
  matching. An empty or blank query returns an empty vec.
- Tasks match title, tag, and assignee. Documents match title,
  tag, owner, and body. Rooms match name. Messages match text and
  sender. Agents match name and specialty. Members match name and
  role.
- `title` is the task or document title, the room, agent, or member
  name, or the message text. Subtitles:
  - Task: `"Task, {project name}"`, falling back to the status
    label (`"Task, Todo"`) when the project is unknown.
  - Document: `"Dokumen, {tag}"`.
  - Room: `"Room, {project name}"`.
  - Message: `"Pesan di #{room name}, {sender}"`.
  - Agent: `"Agent, {specialty}"`.
  - Member: `"Anggota, {role}"`.
- Ranking: within each kind, title or name starts-with matches
  come before contains matches, each group keeping seed order.
  Kind order is fixed: Task, Document, Room, Message, Agent,
  Member.

## Phase 04 additions

Phase 04 adds agent profiles, delegation, approvals, routines, and
skills and memory to the store. Everything in Phase 02 and 03 still
applies. No database was picked, no auth was added, no realtime
layer was added.

### New types

```rust
pub enum RiskLevel { Low, Medium, High } // labels Rendah/Sedang/Tinggi
pub enum ApprovalStatus { Pending, Approved, Rejected } // Menunggu/Disetujui/Ditolak

pub struct Approval {
    pub id: String,       // ap1..ap3 pending, ap4..ap6 decided
    pub agent: String,
    pub time: String,     // "05:12" asked, or "20 Nov" decided date
    pub title: String,
    pub reason: String,
    pub risk: RiskLevel,
    pub status: ApprovalStatus,
    pub decided: String,  // decision date label, empty while pending
}

pub struct Routine {
    pub id: String, // r1..r5
    pub name: String,
    pub description: String,
    pub agent: String,
    pub initials: String, // "TA", "RA", ...
    pub schedule: String,
    pub last_run: String,
    pub next_run: String,
    pub enabled: bool,
}

pub enum SkillStatus { Tested, New } // Teruji/Baru

pub struct AgentSkill {
    pub id: String, // s1..s4
    pub name: String,
    pub agent: String,
    pub learned_from: String,
    pub used_count: u32,
    pub status: SkillStatus,
}

pub struct MemoryEntry {
    pub id: String, // mem1..mem4
    pub text: String,
    pub source: String,
    pub reviewed: bool, // unreviewed memory is not used for decisions
}

pub struct AgentPermission {
    pub agent_id: String,
    pub move_todo: bool,
    pub prioritize: bool,
    pub send_without_approval: bool,
    pub delete_task: bool,
}

pub enum PermissionKey { MoveTodo, Prioritize, SendWithoutApproval, DeleteTask }

pub struct Delegation {
    pub id: String, // del1, del2, ...
    pub agent: String,
    pub task_title: String,
    pub time: String, // "baru saja"
    pub result: String,
}
```

### New trait methods

```rust
fn agent(&self, id: &str) -> Option<Agent>;
fn approvals(&self) -> Vec<Approval>;
fn pending_approval_count(&self) -> usize;
fn decide_approval(&mut self, id: &str, approved: bool) -> bool;
fn undo_approval(&mut self, id: &str) -> bool;
fn routines(&self) -> Vec<Routine>;
fn set_routine_enabled(&mut self, id: &str, enabled: bool) -> bool;
fn agent_skills(&self) -> Vec<AgentSkill>;
fn memories(&self) -> Vec<MemoryEntry>;
fn mark_memory_reviewed(&mut self, id: &str) -> bool;
fn agent_permission(&self, agent_id: &str) -> Option<AgentPermission>;
fn set_agent_permission(&mut self, agent_id: &str, key: PermissionKey, value: bool) -> bool;
fn delegate_task(&mut self, task_id: &str, agent_name: &str) -> bool;
fn delegations(&self) -> Vec<Delegation>;
fn tasks_for_agent(&self, agent_name: &str) -> Vec<Task>;
```

- `decide_approval` only decides a Pending item (deciding twice
  returns `false`) and stamps `decided` as `"21 Nov 2026"`.
  `undo_approval` returns a decided item to Pending and clears the
  stamp; undoing a Pending item returns `false`.
- `delegate_task` sets the task assignee to the agent name, flips
  that agent to Active, appends a `Delegation` row (`result`
  `"Ditugaskan, menunggu agent bekerja"`) and a TaskAssigned
  notification. Assignment and status only: no agent reply is
  generated. Returns `false` when the task id does not exist.
- Seed permissions match the Task Agent profile frame for all six
  agents: move and prioritize on, send without approval and delete
  off.
- Seed approvals: 3 pending (ap1 Hapus 4 task, Low; ap2 Merge PR
  #42, Medium; ap3 Kirim email ke 3 prospek, High) and 3 decided
  history rows (ap4-ap6, 18-20 Nov). Seed routines: 5, 4 enabled;
  the event-based "Uji rilis staging" (r5, "Setiap rilis") is off
  by design. Seed skills: 4 (3 Teruji, 1 Baru). Seed memories: 4
  (2 Ditinjau, 2 Belum ditinjau).
- Tests: 17 passed, 0 failed (4 new Phase 04 tests).

## Verification

From `~/workspace/paws/rust`, with
`export PATH="$HOME/.cargo/bin:$PATH"`:

```sh
cargo check --workspace --all-targets
cargo check -p paws-app --target wasm32-unknown-unknown
cargo test -p paws-core
trunk build --release
```

All four were clean at handoff (21 Nov 2026): no errors, no
warnings, 5 core unit tests passing (seed counts, move/update,
checklist/comment, message to task, search/backlinks). Phase 02
added a 6th test, `add_and_update_document` (new documents start as
`d7` with status `Draf`, body edits mark `baru saja`, a new
`[[Arsitektur Paws]]` link adds a fourth backlink to `d1`). Server smoke
test: `/` 200, `/api/health` 200
(`{"service":"paws-server","status":"ok","version":"0.1.0"}`),
`/agents` 200, `/project/paws-rewrite/board` 200.

## Phase 05 additions (21 Nov 2026): persistence, auth, realtime

### Snapshot (the sync payload)

`paws-core` gained a serde `Snapshot` type: the whole workspace
(members, agents, projects, tasks, rooms, messages, documents,
notifications, approvals, routines, skills, memories, permissions,
delegations) plus the id counters, so a reopened store hands out
the same next ids. `MemoryStore::snapshot()` /
`from_snapshot()` convert. Member/Agent/Notification carry
`&'static str` fields, so they travel as owned DTOs
(`MemberDto`, `AgentDto`, `NotificationDto`) and convert back via
`Box::leak` (bounded: seed data only; strings never change
through the store API except `Agent.status`, a `Copy` enum).
The snapshot is the server sync payload and the SQLite
load/save shape. Documents: body is a TEXT column in SQLite
and that column is the source of truth; there is no file sync
(BSD Q16 answered for this phase). Activity has no table: the
app derives the activity stream from tasks/messages/approvals,
as Phases 02-04 did.

### SqliteStore (`crates/paws-sqlite`)

`SqliteStore` implements `WorkspaceStore` as a write-through
cache over an in-memory `MemoryStore` (identical semantics:
notifications, counters, search ranking, backlinks; zero logic
duplication). Every mutation delegates to the inner store, then
persists the whole workspace in one transaction. Migrations
`001`-`009` in `crates/paws-sqlite/migrations/` follow BSD
001-008 adapted to SQLite, plus `009_auth.sql` (users +
sessions). Ordering rule: `replace_snapshot` persists the
incoming snapshot FIRST, then swaps the in-memory store. If
the write fails, memory and SQLite still agree on the old
snapshot and the next push can succeed. (Swapping first wedged
the server: memory held a bad snapshot, SQLite the old one,
and every later persist failed on the same rows.) The same
swap-first hazard exists in the per-entity mutation methods;
they are only exercised by tests and the server write path
uses `replace_snapshot`. `SqliteStore` owns a single-threaded
Tokio runtime and calls `block_on` on it (the trait is sync,
sqlx is async): it must be called from outside a Tokio runtime
context (plain threads, `spawn_blocking`, tests). A failed
persist panics loudly instead of silently losing data.

### Server sync and auth (`crates/paws-server`)

- `POST /api/state` replaces the snapshot (diffed against the
  old one, see below), `GET /api/state` returns it.
  `PAWS_STORE=memory` keeps the workspace in memory; auth
  still uses the SQLite file either way.
  Phase 14.1: the replace is a merge, not a raw overwrite
  (`Snapshot::merge_server_created`): the server-created
  collections (`chat_intents`, `runner_claims`, `runner_runs`,
  `runner_states`, `queue_items`, `progress_cards`,
  `policy_audit`) are unioned with the stored ones, the server
  record winning on a key collision, and every `next_*` counter
  takes the max. Phase 16 adds `a2a_tasks` and `remote_agents`
  to that union. Phase 21 adds `agent_connections`,
  `agent_threads`, and `thread_turns` (server copy wins, so a
  stale push can never roll a probed status back to
  NotLoggedIn, wipe a thread, or un-approve a turn) plus
  `next_thread_num` to the maxed counters. Accepted trade-off,
  same as `remote_agents`: a custom connection deleted through
  the server endpoint is resurrected by a stale push that still
  carries it. A push whose `snapshot_version` is below the
  server's is refused with 409 before any write, and the client
  shows a wajib-reload banner and stops pushing.
- Auth: Argon2id password hashing, session token 32 random
  bytes hex, cookie value `token.HMAC-SHA256` (keyed by a
  secret), only the SHA-256 of the token stored in the
  `sessions` table. Secret from `PAWS_SESSION_SECRET` (>= 16
  chars), else a file `.paws_session_secret` next to the DB
  (created once, mode 0600, so sessions survive restart), else
  ephemeral random with a log line. Cookie: HttpOnly,
  SameSite=Lax, Path=/, Max-Age 30 days, no `Secure` flag
  (plain HTTP localhost; revisit when a public domain lands).
- `GET /api/setup/status`, `POST /api/setup` (409 once a
  founder exists; password >= 8 chars; username defaults
  "Arya", role Founder), `POST /api/login` (case-insensitive
  username, one generic error for unknown user / wrong
  password), `POST /api/logout`, `GET /api/me`.
  `/api/state` and `/api/events` require a session;
  `/api/health` and `/api/setup/status` stay open. Unknown
  `/api/*` paths answer 404 (the SPA fallback never serves
  them). No roles yet: Founder-only toggles are not enforced
  beyond "logged in as founder".

### SSE event kinds (`GET /api/events`, `crates/paws-server/src/events.rs`)

One-way, server to client. The server derives events by
diffing the snapshot before and after a `/api/state` push
(`diff_snapshots`); the browser never tells the server what
changed. Kinds (`event:` field; `data:` is the JSON event):

- `task.created` — a task id the client did not have before.
- `task.moved` — a task changed status column (title is
  "Todo -> Done").
- `task.updated` — a task changed in any other way.
- `message.sent` — a new room message.
- `approval.decided` — a pending approval became approved or
  rejected.
- `notification.created` — a new notification (drives the bell).
- `delegation.created` — a new delegation log row.
- `mail.received` — a new IRIS message arrived (Phase 06). The
  server mail watcher broadcasts this when its inbox poll finds
  a message id the store did not have; the watcher also sends
  `notification.created` for the same id. Not produced by
  `diff_snapshots` (the watcher mutates the server store
  directly, not through a `/api/state` push).
- `social.scheduled` — an approved draft was created in Sebarin
  by the server social watcher (Phase 07). The client
  re-fetches; the watcher also sends `notification.created` for
  the same id. Not produced by `diff_snapshots`.
- `social.status` — a Sebarin post's read-back status became
  terminal (published, partial, failed, or canceled, Phase 07).
  The client re-fetches; the watcher also sends
  `notification.created`. Not produced by `diff_snapshots`.
- `state.changed` — anything else changed (fallback, so no
  push is ever silent).

The client subscribes and re-fetches the affected data over
`/api/state`; it never patches its own state from an event
payload. Events are NAMED: `EventSource.onmessage` only fires
for unnamed events, so the client must register a listener per
kind (see `start_sse` in `crates/paws-app/src/app.rs`).

### Sync rules (client, `crates/paws-app/src/sync.rs`, `app.rs`)

- Boot: fetch `/api/me`; if logged in, fetch `/api/state`
  into the store, set the `synced` flag, then `start_sse`.
- Push: every store change POSTs the whole snapshot; skipped
  until `synced` (the seed never overwrites saved state), and
  skipped when the snapshot JSON equals `last_synced` (a
  re-fetch/push cannot echo itself).
- Sync is last-writer-wins: no per-field merge. Two clients
  pushing concurrently resolve to whichever snapshot the
  server stored last. Rapid successive pushes are
  fire-and-forget; in-order arrival is not guaranteed (fine
  on localhost, single user).
- Auth gate: the shell renders only when logged in; otherwise
  the full Setup/Login pages. Topbar shows a "Live" indicator
  while SSE is connected and a "Keluar" logout button.
- Debug props on `window` (for Playwright observation):
  `__paws_sse_connected` ("1"/"0"), `__paws_sse_last` (last
  event JSON).

## Phase 06 additions (21 Nov 2026): IRIS mail

- Types (`paws-core`): `EmailMessage` (metadata only, field
  names exactly the IRIS `MessageSummary`), `EmailDetail`
  (flattens the summary, adds `text_body`, `html_body`, `cc`,
  `message_id`, `references`, `attachments`, `body_source`),
  `EmailAttachment`. `Task.related_email` is the IRIS message
  id a task was converted from; `TaskUpdate.related_email` is
  doubly optional like the other relations. `Snapshot` gains
  `emails: Vec<EmailMessage>` (starts empty; mail is never
  seeded as sample data). `NotificationKind::NewMail` and
  `NotificationTarget::Email(id)` (opens `/mail`).
- Trait methods: `emails`, `email`, `upsert_email` (silent),
  `record_emails(mailbox_id, messages)` (upsert + one `NewMail`
  notification per NEW id; returns the fresh ids),
  `mark_email_read` (cached flag only), `email_to_task`
  (title from subject, description from `email_task_content`:
  sender, date, preview, link back `/mail` + message id, tag
  `"Email"`), `tasks_linked_to_email`.
- SQLite (`crates/paws-sqlite`, migration `010_email.sql`):
  table `emails` (metadata only, no bodies), column
  `tasks.related_email`. `notification_kind` gains `NewMail`.
- Server (`crates/paws-server`, `src/iris.rs`): reqwest +
  rustls client for the verified IRIS webmail API (session
  cookie `iris_session`, CSRF cookie `iris_csrf` + header
  `x-csrf-token`, login via `POST /auth/login`, re-login on
  401, session cached 30 min). Config from env only:
  `IRIS_API_URL` (default `https://mail.meowlabs.id`),
  `IRIS_MAILBOX_ID`, `IRIS_EMAIL`, `IRIS_MAILBOX_PASSWORD`;
  unconfigured when any of the three is missing/empty. The
  password is never logged, returned, or persisted. Endpoints
  (all require a Paws session): `GET /api/mail/status`
  (`{ configured, mailbox_id, email, reachable, last_error }`),
  `GET /api/mail/messages?folder&limit` (folders `inbox`,
  `sent`, `drafts`, `trash`; limit clamped 1..50),
  `GET /api/mail/messages/:id`, `POST /api/mail/send`
  (`{ to[], subject, text }` → IRIS `{ pending: true, id,
  send_at }`, 10-second undo window), `POST
  /api/mail/messages/:id/seen`. Unconfigured → 503; IRIS
  failure → 502 with the IRIS error text.
- Mail watcher (`watch_mail` in `main.rs`): while configured,
  polls the inbox list every `IRIS_POLL_SECS` seconds
  (default 60, min 15), records fresh metadata into the server
  store (SQLite) via `record_emails`, and broadcasts
  `mail.received` + `notification.created` per new message.
  While unconfigured it only sleeps; no login is attempted.
- Client (`crates/paws-app`): page `/mail` (list per folder,
  plain-text body only, compose + send, Jadikan task),
  sidebar Mail item, `mail.received` in the SSE kind list,
  `NotificationTarget::Email` navigates to `/mail`, Settings
  reads the IRIS status live (Sebarin/Zapsend shown "Nanti").
- Live calls UNTESTED: no mailbox credential has been
  supplied, and the live IRIS login additionally requires a
  browser-minted Turnstile token a server cannot mint (see
  `INTEGRATIONS.md`). The server reports this plainly in
  `/api/mail/status` instead of faking a connection.

## Phase 07 additions (22 Nov 2026): Sebarin social

- Types (`paws-core`): `SocialPost` (id `sp<N>`, `content`,
  `account_ids`, `platforms`, `scheduled_at` RFC 3339,
  `sebarin_post_id`, `status`, `error`, `approval_id`
  `ap-social-<id>`, `created_at`), `SocialPostStatus` (Draft,
  Approved, Scheduled, Published, Partial, Failed, Canceled,
  Rejected; `is_terminal` for the five terminal states;
  Indonesian `label()`), `sebarin_status_to_social` (maps a
  Sebarin post status string to `SocialPostStatus`, or `None`
  for an unknown status, so the caller keeps the current
  state instead of guessing). `Snapshot` gains `social_posts:
  Vec<SocialPost>` (starts empty; social posts are never
  seeded as sample data) and `next_social_num`.
  `NotificationKind::SocialPublished` (target page `/social`).
- Trait methods: `social_posts`, `social_post`,
  `add_social_post(content, account_ids, platforms,
  scheduled_at, source)` (creates the draft AND its linked
  approval atomically; approval agent `"Sebarin"`, risk
  Medium, title names the targets, reason carries the
  preview, schedule, and source; returns the draft id),
  `set_social_accounts` / `set_social_schedule` (Draft only;
  both keep the linked approval title/reason in sync; after
  approval the accounts and schedule are fixed),
  `cancel_social_draft` (Draft/Approved only; rejects the
  linked approval too), `record_sebarin_created(draft_id,
  sebarin_post_id, scheduled_at)` (Approved only; flips to
  Scheduled + `SocialPublished` notification),
  `record_sebarin_status(draft_id, status, error)` (Scheduled
  only, to a terminal status + notification),
  `message_to_social_draft(message_id)` (a Room message
  becomes a draft with no accounts and no schedule, source
  `"Room"`; accounts and schedule are picked on `/social`
  while it is still Draft). `decide_approval` flips the
  linked draft (Approved/Rejected); `undo_approval` refuses
  drafts already Scheduled or beyond.
- SQLite (`crates/paws-sqlite`, migration `011_social.sql`):
  table `social_posts` + index. Counters now 10, including
  `next_social_num`.
- Server (`crates/paws-server`, `src/sebarin.rs`): reqwest +
  rustls client for the verified Sebarin API (header
  `x-api-key: sb_live_...`). Config from env only:
  `SEBARIN_API_URL` (default `https://sebarin.meowlabs.id`),
  `SEBARIN_API_KEY`; unconfigured when the key is missing or
  empty. The key is never logged, returned, or persisted.
  Verified endpoints (from the live Sebarin source, head
  ce37d14): `GET /api/v1/accounts`, `POST /api/v1/posts`,
  `GET /api/v1/posts/{id}`, `POST /api/v1/posts/{id}/cancel`.
  Sebarin error bodies (`{"error": {"code", "message"}}` or
  `{"error": "..."}`) are surfaced verbatim; HTTP 4xx is
  Permanent (the watcher records the draft Failed with that
  text), HTTP 5xx/network/broken JSON is Transient (the
  watcher retries next poll). Endpoints (all require a Paws
  session): `GET /api/social/status` (`{ configured,
  reachable, account_count, last_error }`),
  `GET /api/social/accounts`, `POST
  /api/social/posts/{id}/cancel`. Unconfigured → 503; Sebarin
  failure → 502 with the Sebarin error text.
- Social watcher (`watch_social` in `main.rs`): while
  configured, every `SEBARIN_POLL_SECS` seconds (default 60,
  min 15) it (1) publishes: an `Approved` draft with no
  Sebarin post id is created in Sebarin (`POST /v1/posts`;
  skipped with a warning when no account is picked), then
  recorded via `record_sebarin_created` and broadcast as
  `social.scheduled` + `notification.created`; a permanent
  Sebarin rejection records the draft Failed with Sebarin's
  own text, a transient failure leaves the draft for the next
  poll; (2) refreshes: a `Scheduled` draft is read back (`GET
  /v1/posts/{id}`, at most 5 per cycle), a terminal status is
  recorded with the first failed target's error text and
  broadcast as `social.status` + `notification.created`.
  While unconfigured it only sleeps; no call is ever attempted
  without the API key. The Persetujuan decision is the only
  publish trigger: a `Draft` is never sent.
- Client (`crates/paws-app`): page `/social` (composer: text
  + WIB schedule + account picker; draft list newest first
  with status badge, targets, schedule, Sebarin post id, and
  Sebarin error text; account picker + schedule editor for
  Drafts; "Lihat di Persetujuan" for Drafts; "Batalkan draft"
  locally for Draft/Approved; "Batalkan di Sebarin" for
  Scheduled), "Jadikan draft sosial" button on Room messages,
  `ap-social-*` consequence in Persetujuan, sidebar Sosial
  item (new `share-2` Lucide icon), `social.scheduled` +
  `social.status` in the SSE kind list, Settings reads the
  Sebarin status live (Zapsend shown "Nanti"). Schedule input
  is `datetime-local` read as WIB (`+07:00` appended); the
  server never guesses a timezone.
- Live calls UNTESTED: no Sebarin API key has been supplied,
  and Sebarin's own prod Discord accounts hold invalid
  webhooks with no Telegram account, so even a keyed first
  publish would fail at the Sebarin worker (post aggregates
  to `failed`, watcher records Sebarin's error verbatim). The
  server reports this plainly in `/api/social/status` instead
  of faking a connection.

## Phase 09 additions (23 Nov 2026): Lark/OpenBot adoption

Source: research report `~/workspace/research_notes/lark-openbot-paws-research-20261123-1043/report.md`
§4.1 A1–A21 / §4.2 drop; design FigCraft v17
(`paws-full-v17.figcraft`, sha256
`b543b0c9864b390437a94a2dda89f2384b1a06dd0e1f829295fe7289b8421dad`,
6620 nodes, 24 frames, extends "04 Agents v2"). Sandbox only,
NOT deployed. 15 items adopted (A1, A2, A3, A5, A6, A7, A8, A9,
A10, A11, A12, A13, A15, A16, A18). OUT of scope, recorded open:
A4 (per-tool approval flags + ask_human pause/resume), A14
(external actor signed webhook), A17 (cron jitter/diagnosis),
A19 (fast verifier/injection screen), A20 (Grok Bot import),
A21 (Telegram adapter). Deliberately NOT adopted: one computer
per agent, full-access / approvalPolicy never, PolyForm code,
CopilotKit Intelligence / Helm / K8s, run_shell without sandbox,
Firecracker / macOS, Jev proprietary, Lark platform lock-in.

- No real agent execution, no model calls, no fake replies.
  Queue + handoff + progress are state machines over the
  store; a "run" is a queued job record, not a live LLM call.
- `paws-core`: new module `phase09.rs` (types, seeds, helpers,
  13 tests). Constants: `MAX_BOT_HOPS = 20`,
  `ROUTINE_MIN_MINUTES = 15`, `MAX_ENABLED_ROUTINES = 20`,
  `ROUTINE_MAX_FAILURES = 10`, `MAX_CONCURRENT_RUNS = 4`,
  `RISKY_TOOLS = ["send_mail", "publish_social",
  "send_transfer", "run_shell"]`. New dep `sha2 = "0.10"`
  (plus `serde_json` in core deps) for `sha256_hex`.
- A2 handoff: `RoomHandoff { room_id, hops, held_from,
  held_to, held_text }`, `HandoffOutcome` (Delivered / Held /
  BlockedHopLimit). `request_handoff` blocks at 20 hops, holds
  when the target agent is busy (one run at a time), and logs
  an activity row. A human message (`add_message` from a
  non-agent sender) resets the room hop count. `reset_hops`,
  `release_held_handoff`.
- A3 policy gateway: `PolicyRule { id, name, tool, effect
  (Allow/Deny), agent, initiator (Person/Routine/Agent),
  pattern, project, always_allow }`, `PolicyDecision`
  (Permitted / Refused / Failed), `PolicyAudit { id, time,
  tool, intent, agent, initiator, command, decision, rule_id,
  reason }`. `evaluate_policy` is deny-before-allow; a broken
  rule (empty tool) is Failed; no matching rule is Refused
  (fail-closed). `evaluate_and_audit` writes the audit row
  BEFORE returning the decision (audit-before-action).
  `set_always_allow` / `remove_always_allow` persist an
  Always-allow rule; deny still wins. Seed rules pol1–pol9:
  deny routine send_mail / publish_social / send_transfer,
  deny run_shell for everyone, allow person send_mail /
  publish_social / send_transfer / create_task / read_only.
- A1 actor/inbox: `Actor` (human member, agent, external),
  `InboxItem`; `inbox_count(actor_id)` surfaces per-actor
  unread counts. One run at a time per agent + global cap
  (`MAX_CONCURRENT_RUNS = 4`); helpers `agent_busy`,
  `running_run_count`, `all_actors`.
- A6 FIFO queue: `QueueItem { id, agent, title, status
  (Queued/Running/Paused/Canceled/Done), created_at }`,
  `enqueue`, `pause_queue_item`, `resume_queue_item`,
  `cancel_queue_item`, `start_next_queued`, `queue_for_agent`.
  `delegate_task` enqueues instead of pretending instant
  execution.
- A7 single-owner channel: `TaskOwnership { task_id, owner,
  state (Active/Paused/Archived) }`, `task_owner`,
  `task_owners`, `set_task_owner`, `reassign_task` (moves
  ownership, logged), `stop_task`, `resume_task`,
  `archive_task`.
- A8 routine guardrails: `Routine` gains `schedule_minutes`
  and `failure_count`. `add_routine` rejects schedules under
  15 minutes; `set_routine_enabled` refuses enabling past 20
  enabled routines (a 21st routine is created disabled);
  `record_routine_failure` auto-offs after 10 consecutive
  failures (with a journal entry); `record_routine_success`
  resets the count; `routine_fire` never interrupts a running
  turn and is skipped+journalled when its agent is
  unavailable.
- A12 thread todos: `ThreadTodo { id, room_id, text, done,
  created_by }`, `thread_todos`, `add_thread_todo`,
  `toggle_thread_todo`. Shown above the Room composer, durable
  across restart.
- A10 version-guarded skills: `AgentSkill` gains `version`
  (seed 1, `default_skill_version() -> 1`).
  `revise_skill(id, expected_version, name)` refuses on
  mismatch; old versions are kept in `skill_revisions`.
  `install_skill_revision` installs a chosen old revision;
  updating the library never silently updates installed
  copies. `create_skill_draft` / `save_skill_draft` /
  `skill_drafts`: a draft saves ONLY when Arya presses the
  save button (no auto-save of agent-drafted skills).
- A11 deferred MCP: `McpTool { name, server, loaded, schema
  }` registry lists names only; `load_mcp_tools(query)` /
  `load_mcp_tools_for_agent(agent, query)` load schemas on
  demand; `loaded_mcp_tools(agent)` records the loaded set per
  agent. No real MCP server. Seed registry (8 names, unloaded):
  linear.list_issues, linear.create_issue, notion.search,
  notion.create_page, github.list_prs, github.read_file,
  drive.search, drive.read_file.
- A15 progress cards: `ProgressCard { id, agent, room_id,
  title, steps (ProgressStep { label, state Pending /
  InProgress / Done }), state (Running / Paused / Interrupted
  / Done), context }`, `start_progress`, `advance_progress`,
  `interrupt_progress` (full context preserved),
  `resume_progress`, `progress_for_room`. SSE event
  `progress.updated`.
- A16 three-layer commands: `CommandDef { id, name, layer
  (Shortcut / Api / Raw), command, dry_run, domain,
  skill_pack }`, `add_command`, `run_command(id, dry_run,
  args_json) -> CommandResult { ok, data, meta }` (structured
  JSON envelope). Dry-run previews only, never executes side
  effects; `task.create` goes through the policy gateway.
  Seed commands cmd1–cmd3 (`task.list` Api, `task.create`
  Shortcut, `room.summary` Shortcut dry_run) with per-domain
  SKILL.md packs (tasks/SKILL.md, rooms/SKILL.md).
- A5 approval card: `Approval` gains `command` (exact command
  text, shown on the Persetujuan card). `add_transfer` sets
  `zapsend send --to <host> <file>`; `add_social_post` sets
  `sebarin publish <id>`; seeds ap1–ap3 carry "hapus 4 task
  selesai", "merge PR #42", "kirim email ringkasan ke 3
  prospek". Always-allow is a persisted rule (deny wins) +
  per-project trusted command patterns (scoped to project,
  file writes still ask).
- A18 3-layer bot definition: `AgentDefinition { agent_id,
  runtime, workspace_path, pose, colour, instructions,
  repo_instructions }`, `agent_definition(id)` (default-built
  from seed data when no stored definition exists; poses
  task=working, research=thinking, code=wizard,
  knowledge=reading, pm=idea, qa=sunglasses; runtime "VPS
  bersama Meow Labs (runtime.yaml)"; workspace
  `/home/meowlabs/paws/agents/<id>`; repo instructions reference
  AGENTS.md). Computer surface = "Ruang kerja" folder+tools on
  the shared VPS, explicitly NOT one computer per agent.
- A13 activity log: `ActivityEvent { id, time, thread_id,
  actor, kind (Delivery / Queueing / Pickup / RunStatus /
  Settlement / Handoff), text, run_id }`, `activity_events`,
  `activity_for_thread`, `activity_for_agent`,
  `activity_for_run`. Room "Log aktivitas" panel + agent
  profile Activity surface.
- A9 transfer manifest: `Transfer` gains `manifest:
  Option<TransferManifest { owner, recipients, size_bytes,
  sha256 }>`. `record_received_file_with_manifest` computes
  the manifest on receive; `verify_transfer_manifest(id,
  sha256)` fails the transfer (and logs) on mismatch. The
  server watcher (`watch_zapsend` Job 2) reads each new inbox
  file's bytes, computes SHA-256, and records it with the
  manifest (owner "Zapsend", recipients ["Arya"]); unreadable
  files fall back to plain `record_received_files`.
- Snapshot: 10 new counters (`next_policy_num` seed 10,
  `next_audit_num`, `next_queue_num`, `next_todo_num`,
  `next_draft_num`, `next_progress_num`, `next_command_num`
  seed 4, `next_activity_num`, `next_actor_num`,
  `next_inbox_num`; all others seed 1). All new Snapshot
  fields have `#[serde(default)]`; `from_snapshot` seeds
  policy rules / MCP tools / commands when empty (old
  snapshots) and clamps counters.
- `paws-sqlite`: migration `014_phase09_lark_openbot.sql` (16
  new tables: external_actors, inbox_items, room_handoffs,
  policy_rules, policy_audit, queue_items, task_owners,
  thread_todos, skill_drafts, skill_revisions, mcp_tools,
  mcp_loads, progress_cards, commands, activity_events,
  agent_definitions; plus ALTERs: agent_skills.version,
  routines.schedule_minutes/failure_count, approvals.command,
  transfers.manifest_json). `COUNTER_KEYS` extended 11 → 21.
  Persist-first rule still applies: `replace_snapshot`
  persists FIRST then swaps; persist deletes/inserts all 16
  new collections.
- Server (`crates/paws-server`): `diff_snapshots` gains
  `progress.updated` (new card or state/steps changed),
  `queue.updated` (new item or status change),
  `handoff.updated` (hops or held state changed),
  `policy.audit` (new audit row). `ServerStore` gains
  `record_received_file_with_manifest` wrapper. Zapsend client
  gains `inbox_dir()` accessor (Phase 09, A9).
- Client (`crates/paws-app`): SSE `KINDS` 13 → 17 (the four
  new kinds above). Pages: Agent Directory gains the FIFO
  queue strip (running/waiting/paused + Jeda/Lanjutkan/
  Batalkan), single-owner badge, and 3-layer definition block
  per card; Agent Profile gains the 8-surface tab strip
  (Conversations, Routines, Memory, Skills, Apps, Computer,
  Approvals, Activity) mapped to existing modules, a live
  Activity surface, and the 3-layer Computer section (Research
  Agent is the full 8-surface profile, FigCraft v17); Persetujuan
  gains the Policy tab/panel (rules + audit log + "Uji
  gateway" buttons) and shows the exact command per card with
  an Always-allow button; Room gains the handoff panel (hop
  count, held notice), progress cards with Jeda/Lanjutkan,
  thread todos above the composer, "Log aktivitas", and
  per-actor inbox counts (first-mention send calls
  `request_handoff`); Routines gains the guardrail panel, the
  failure counts, the add-routine form (rejects <15 min), and
  a "Simulasikan kegagalan" button per routine; Skills gains
  the version-guard panel (revise form with version input,
  revision history, install), the skill-creator draft section
  (save button only), the deferred MCP panel, and the
  three-layer commands panel (dry-run toggle, SKILL.md packs,
  JSON envelope display); Transfers shows the manifest
  (owner, recipients, size, SHA-256) + verify note; Delegate
  notes FIFO enqueue and lists owner actions
  (Stop/Resume/Reassign/Archive).
- Tests: core 44 passed (13 Phase 09 tests in phase09.rs),
  sqlite 7 passed (incl. `phase09_collections_survive_restart`
  and the 16-table + seed-count assertion), server 25 passed
  (incl. `diff_phase09_progress_queue_handoff_policy`); total
  76 passed, 0 failed. `cargo check --workspace` clean, zero
  warnings (host + wasm).

## Phase 10 additions (23 Nov 2026): bisa dipakai

Goal Arya 23 Nov 19:24 WIB: "sekarang goals adalah bisa
dipake, hilangkan placeholder dan isi fitur yg setengah jadi
dll". Source: `~/workspace/paws/docs/PHASE10-AUDIT.md`
(HAPUS / SELESAIKAN / GANTI / BUTUH ARYA). Sandbox only, NOT
deployed, live DB untouched. No FigCraft v18; no big new
features (Timeline/Calendar/Table board tabs stay out, v18
candidate).

- Fresh DB starts EMPTY. `seed.rs` no longer seeds user
  content: 0 projects, 0 tasks, 0 documents, 0 messages, 0
  notifications, 0 approvals, 0 routines, 0 skills, 0
  memories. Kept as system definitions, not user content: 6
  agents, 3 members (Arya/mus/Meow), policy rules pol1-pol9,
  MCP registry (8 names), commands cmd1-cmd3.
- New `WorkspaceSettings { guest_read_public (default false),
  new_member_needs_approval (default true), agent_move_todo
  (default true), agent_send_without_approval (default
  false) }`, stored in the `workspace_settings` table
  (migration `015_phase10_settings.sql`) and edited from
  Settings; the two agent toggles also apply to every agent's
  permission record, so the setting is enforced, not just
  displayed.
- New trait methods (`WorkspaceStore`): `delete_task`,
  `update_message`, `delete_message`, `update_document_meta`
  (title/status/tag), `delete_document`, `delete_project`,
  `delete_room`, `delete_routine`, `set_skill_status`,
  `add_skill` / `delete_skill`, `add_memory` /
  `delete_memory`, `update_agent_profile` (capabilities/tools/
  instructions), `workspace_settings` /
  `set_workspace_settings`, `clear_seed_data() ->
  SeedCleanup`, `record_manual_mail_send(to, subject) ->
  String` (creates a decided/Approved history approval
  `ap-mail-<n>`, agent "Arya (manual)", risk Medium, never
  pending). Cascades: `delete_task` removes task_owners;
  `delete_document` clears `related_doc` on tasks;
  `delete_project` removes tasks+owners, rooms+messages+
  handoffs/thread_todos/progress, documents; `delete_room`
  removes messages+handoffs/thread_todos/progress.
- `clear_seed_data` deletes ONLY rows with exact retired seed
  ids (projects paws-rewrite/waras-fase-4/zapsend, tasks
  t1-t12, documents d1-d6, messages m1-m3, notifications
  n1-n3, approvals ap1-ap6, routines r1-r5, skills s1-s4,
  memories mem1-mem4) and returns per-collection counts.
  Retired seed ids are NEVER re-issued, or the cleanup would
  delete user data: fresh counters start above the ranges
  (tasks t13, messages m4, documents d7, notifications n4),
  `add_routine` / `add_skill` / `add_memory` use max-suffix+1
  with floors (r6, s5, mem5), and `from_snapshot` clamps all
  four counters with the same floors. Regression test
  `phase10_delete_and_seed_cleanup` proves user rows survive
  a cleanup. This was a real bug found by the Phase 10
  Playwright run (user tasks t1-t3 were deleted by the
  cleanup before the fix); the audit text assumed seed ids
  would stay unique, which the old counters violated.
- `AgentDefinition` gains `capabilities: Vec<String>`
  (persisted as `agent_definitions.capabilities_json`,
  migration 015); defaults come from the seed agent's
  responsibilities. Profile capabilities/tools/instructions
  are now store-backed and editable (`update_agent_profile`),
  with work history/reports from live delegations, queue,
  activity, and tasks.
- `Snapshot` gains `settings: WorkspaceSettings` and
  `next_mail_num: u32`. `COUNTER_KEYS` 21 → 22
  (`next_mail_num`). All new Snapshot fields have
  `#[serde(default)]`.
- Permission enforcement: `delete_task` off hides the board
  drawer "Hapus task" button entirely (verified: hidden while
  off, appears after the Task Agent profile toggle is turned
  on). `send_without_approval` off means sends go through
  Persetujuan; the policy gateway already denies routine
  `send_mail` (pol1-pol9).
- Mail compose is reachable even when IRIS is not
  configured. Before this fix the "Tulis email" button lived
  inside the configured-only branch, so without IRIS
  credentials Arya could not even open the compose form.
  The compose section now renders always, with honest copy
  when unconfigured ("kirim akan ditolak server sampai
  kredensial diisi"); the server refuses with a clean 503
  (`mail_unconfigured()`), nothing is recorded, and no fake
  success is shown. Manual send still goes through the
  confirm modal (recipient + subject) and is recorded as
  `ap-mail-*` history only on real success.
- Dark theme contrast fix (found by reading the settings
  screenshot): in dark mode `--ink` is near-white, so
  `.pill-primary` (ink fill + white text) and `.btn-primary`
  (accent fill + ink text) were unreadable, as were the
  danger badges (lightened danger fill + white text).
  `[data-theme="dark"]` overrides now use dark `#221D17`
  text on those fills. Light mode untouched.
- Client (`crates/paws-app`): `PhaseNote` deleted
  everywhere; Dashboard KPIs / quick actions / Continue
  Working / My Focus / Activity / Agent Activity are live
  from the store with an honest empty state; Sidebar has no
  Repository nav; Project progress/todo/done/rooms are
  computed live, Repository card gone, delete project +
  create room/task/document from the project page; Board and
  List share Filter (text + assignee + priority) and Sort
  (due/priority/title), due date is `type="date"`, delete
  task from the drawer (permission-gated), Timeline/Calendar/
  Table tabs deleted; Notes title/status/tag editable +
  persist, delete document, `[[...]]` is not linkified inside
  fenced code blocks or inline code; Room @ dropdown matches
  the first word only and closes on Esc, message search,
  edit/delete own message; Agents page has no template
  "Tambah" button or sample banner; Approvals empty state
  names the real sources (Sosial/Transfer/Mail) and the queue
  only fills from real actions; Routines form + guardrails +
  delete; Skills status Teruji/Baru toggle (stored
  `Tested`/`New`), create/delete skill, add/delete memory;
  Settings permission toggles persist, theme Terang/Gelap/
  Sistem persists in localStorage (`paws-theme`), "Undang
  anggota" / fake Supabase/GitHub/Proton rows / Plugin
  marketplace deleted, integrations only IRIS/Sebarin/Zapsend
  read live from `/api/*/status`; Notifications close on
  outside click; palette panel is `max-height: 70vh` with
  `overflow-y: auto` (stays inside an 800px viewport and
  scrolls); NotFound copy is neutral ("Rute ini tidak ada di
  Paws.") with a Dashboard link. Undo toast still stays until
  closed (a decision, not a defect). Quick actions that create
  content make a default row ("Task baru", "Dokumen baru",
  room-1) and navigate to it.
- Tests: core 45 passed (incl.
  `phase10_delete_and_seed_cleanup` with the seed-id
  regression), sqlite 7 passed (incl. settings + deletes
  surviving a reopen), server 25 passed, app 1 passed
  (markdown `[[...]]` code-block test); total 78 passed, 0
  failed. `cargo check --workspace --all-targets` clean, zero
  warnings (host + wasm). `cargo build --release -p
  paws-server` exit 0, `trunk build --release` exit 0.
  Playwright `verify/paws-p10-verify.py` (scratch DB
  `/tmp/paws_p10_verify.db`, port 8182, server stopped
  afterwards, one mid-run restart) 104/104, zero page/console
  errors: fresh DB empty (0 user rows, 6 agents, 3 members),
  all 5 quick actions, board filter/sort/due-date/delete
  with the permission gate, notes meta edit + delete, room @
  dropdown/search/edit/delete, profile capabilities persist,
  approvals honest empty state, routines/skills/memory CRUD,
  settings dark theme + persisted toggles + seed cleanup
  removing 0 rows with user data surviving, mail confirm
  modal + graceful 503 without IRIS and no fake `ap-mail-*`
  record, notifications outside-click, palette Ctrl+K +
  in-viewport + scrollable, NotFound, delegate into the real
  project, persistence after restart (tasks, profile,
  theme), all 14 routes render. Screenshots
  `verify/paws-p10-*.png` (9 files; dashboard-empty,
  board-filter, notes-edit, settings-dark, approvals-empty
  read by the agent).
- Still open (BUTUH ARYA, not faked as done): Sebarin API key
  + a valid Sebarin account (Discord webhook / Telegram);
  Zapsend pull from another device's share folder (not
  built); Timeline/Calendar/Table board (v18 candidate);
  Room multi-agent turn-taking (replaced by Phase 09
  handoff, do not rebuild); A4/A14/A17/A19/A20/A21; sample
  data in the LIVE DB (delete only via the Settings zone, on
  Arya's approval at deploy time; Phase 10 is sandbox only).

## Phase 11 additions (23 Nov 2026): pull Zapsend + board Timeline/Calendar/Table + A4/A17/A19

Arya 23 Nov 20:35 WIB: "pull zapsend, timeline dll kenapa
ga sekalian juga?" Phase 10 deliberately scoped those out
(big features, not placeholder fixes); Phase 11 builds them
for real. Source: this section + `~/workspace/paws/docs/
PHASE11-AUDIT.md`. Sandbox only, NOT deployed, live DB
untouched. No FigCraft v18.

- Zapsend pull. New trait methods (`WorkspaceStore`):
  `add_pull_transfer(host, file_filter) -> String` creates
  a `Receive` transfer in `Draft` AND its linked Persetujuan
  item (`ap-zapsend-pull-<id>`, agent "Zapsend", risk Medium,
  command `zapsend pull --to <host> [--file <filter>]`) in
  one step; `record_zapsend_pulled(transfer_id, files:
  Vec<PulledFile>) -> bool` flips an `Approved` pull draft
  to `Received` with total bytes and, for a single-file pull,
  the file's manifest (owner = source host, SHA-256 from the
  bytes on disk, verifiable with `verify_transfer_manifest`);
  a multi-file pull leaves the draft manifest empty and each
  pulled file is recorded by the inbox scan with its own
  manifest instead; `record_zapsend_pull_failed(transfer_id,
  error) -> bool` flips an `Approved` pull draft to `Failed`
  with the CLI's own error text. `Transfer` gains
  `pull_filter: Option<String>` (serde default); a pull draft
  is a `Receive` transfer with `target_host` set, a plain
  inbox receive has none. `decide_approval` / `undo_approval`
  already flip any transfer by `approval_id`, so the pull
  gate needs no new approval code (the `ap-zapsend-` prefix
  check covers `ap-zapsend-pull-*`).
- Server (`crates/paws-server`, `zapsend.rs` + `main.rs`):
  `ZapsendClient::pull(host, filter)` runs `zapsend --json
  pull --to <host> --dir <inbox_dir> [--file <filter>]`
  (timeout 600s, trusted-host name only, never `--pin` /
  `--tofu` / `--fingerprint`); `parse_pull_body` parses the
  recorded CLI shape (`files: [{name, size, path, ok}]
  count/failed/bytes/transferred`, `path` is the real
  destination because the CLI renames on collision instead
  of overwriting). The CLI exits non-zero when any file
  failed but still prints the JSON, so a parseable answer is
  returned as `Ok` and the caller decides from `failed`.
  Watcher job 1b (between send and inbox scan): approved
  pull drafts run one at a time; each pulled file is hashed
  from its reported `path` (only trusted when it starts with
  the inbox dir, otherwise the name join) and recorded; a
  clean pull becomes `Received`, a partial pull becomes
  `Failed` with the per-file errors (files that did arrive
  are still recorded by job 2), an empty pull becomes
  `Failed` ("tidak ada file yang cocok") instead of looping
  forever on `Approved`, a timeout stays `Approved` for the
  next poll. BUG FIX found while adding job 1b: the send job
  filtered on status only, so an approved pull draft (a
  `Receive` transfer) would have been fed to `send` with an
  empty file name and failed; job 1 now filters `direction
  == Send` too. Pull writes into the inbox directory, so no
  new endpoint is needed: drafts travel over `/api/state`
  like send drafts. Loopback-only verification (see below);
  a pull to a real device still needs a trusted host +
  Tailscale, and the `--plain` PR is still stopped.
- Board Timeline/Calendar/Table (`pages/board.rs`): three
  real views over the same `visible_tasks()` (Phase 10
  filter + sort apply in all five views), sharing the task
  drawer, so a change in one view shows in the others.
  Timeline groups by due date ascending (undated last under
  "Tanpa jatuh tempo"), click opens the drawer. Calendar is a
  monthly grid (prev/next month + "Bulan ini", weekday from
  Zeller's congruence, no date library), tasks on their due
  date, click opens the drawer. Table is one table (Judul /
  Status / Assignee / Prioritas / Jatuh tempo), click opens
  the drawer. Due dates are `YYYY-MM-DD` from the Phase 10
  date input; anything unparseable is treated as undated.
- A4 per-tool approval flags. `McpTool` gains
  `requires_approval: bool` (serde default false; migration
  `016_phase11.sql`); seed flags the two write tools
  (`linear.create_issue`, `notion.create_page`), read tools
  unflagged. New trait methods `set_tool_approval(tool,
  requires) -> bool` / `tool_requires_approval(tool) ->
  bool`. `evaluate_and_audit` refuses a flagged tool called
  by anyone but a person BEFORE consulting the rules, with
  the flag as the audit reason; a person still goes through
  the normal rules (the flag is finer than global on/off,
  not a bypass). Skills page: one "Perlu persetujuan"
  checkbox per MCP tool (persisted). Approvals page: a test
  button "Uji: linear.create_issue dari agent (A4)" writes
  the audit row the same way the send_mail/run_shell test
  buttons do.
- A17 routine jitter / diagnosis / output redaction. New
  pure helpers in `crates/paws-core/src/phase11.rs`:
  `routine_jitter_minutes(id, schedule)` (deterministic
  FNV-1a, +/-10% of the schedule, min +/-1) and
  `routine_jittered_interval_minutes` (never below the
  15-minute floor); `diagnose_routine_failure(reason)` maps
  429 / 401-403 / timeout / agent sibuk / tool-or-skill
  missing / network to one concrete next step, and says
  plainly when the cause is unrecognised; `redact_secrets`
  redacts API-key-like tokens (`sb_live_`, `sk-`, `ghp_`,
  `gho_`, `xoxb-`, `xoxp-`, `AKIA`, `hf_`), `Bearer` tokens,
  private-key blocks, and private IPs (10.*, 192.168.*,
  172.16-31.*), leaving public IPs and ordinary text alone.
  `Routine` gains `last_failure: Option<String>` +
  `diagnosis: Option<String>` (serde default, migration
  016); `record_routine_failure(id, reason)` stores both
  (empty reason becomes "gagal tanpa keterangan"), a success
  clears them. Routines page shows the jittered interval per
  routine, the last failure + diagnosis when present, and a
  per-row reason picker for the simulated failure. The
  Approvals page redacts the exact command and the audit
  reason on display (A17 output filter). No scheduler runs
  routines yet (open since Phase 09): the jitter and the
  diagnosis are the model the scheduler will use, not a
  claim that routines execute.
- A19 fast verifier / injection screen. Pure helper
  `screen_research_draft(text, sources) ->
  VerificationReport { verdict: Pass/Review/Blocked,
  findings, redacted_text }` in `phase11.rs`: blocks
  classic instruction phrases (ID + EN, 14 patterns),
  blocks leaked secrets (redacted in the display copy),
  flags number-carrying sentences with no `[n]` citation
  and no named source from the provided list (capped at 3
  findings). No model call, no provider, no stored data:
  "Lolos" means no pattern fired, never "verified true".
  Surface: a "Periksa draf riset" panel on the Research
  Agent profile only, stateless. Wiring it into the room
  send path needs real agent replies first (Phase 12).
- SQLite migration `016_phase11.sql`: `transfers.
  pull_filter TEXT`, `routines.last_failure TEXT`,
  `routines.diagnosis TEXT`, `mcp_tools.requires_approval
  INTEGER NOT NULL DEFAULT 0`. Save/load updated for all
  three tables; old rows get the defaults.
- Tests: `cargo test --workspace` green, 86 passed, 0 failed
  (core 52, server 26, sqlite 7, app 1). Core 52 = 45 Phase
  10 + 3 new store tests
  `phase11_pull_draft_needs_approval_then_records_manifest`,
  `phase11_per_tool_approval_flags_gate_non_person_calls`,
  `phase11_routine_failure_stores_reason_and_diagnosis` +
  4 `phase11.rs` pure-helper tests; server 26 incl.
  `parse_pull_body_matches_cli_shape`; sqlite 7 incl.
  settings + deletes surviving a reopen. `cargo check
  --workspace --all-targets` clean, zero warnings (host +
  wasm). `cargo build --release -p paws-server` exit 0,
  `trunk build --release` exit 0.
  Playwright `verify/paws-p11-verify.py` (scratch DB
  `/tmp/paws_p11_verify.db`, port 8183, loopback Zapsend
  receiver on 127.0.0.1:53401 with a scratch hosts file,
  server stopped afterwards, one mid-run restart) 72/72:
  pull draft + approval + watcher pull + manifest SHA-256
  + per-file Received transfer, filtered pull, empty pull
  failing terminally, Timeline / Calendar / Table rendering
  + drawer + cross-view status change, A4 toggle persist +
  audit row, A17 jitter + diagnosis + persist, A19
  blocked/clean verdicts, persistence after restart, all 15
  routes, zero page/console errors. Two bugs found by the
  run and fixed: (1) the CLI reports "no file matches
  --file" as a stderr error answer, not an empty files list,
  so the permanent-error arm now translates that one
  message into the Indonesian empty-pull text; (2) the
  Routines row rendered the diagnosis as a flex item and
  blew the page wider than the viewport, so the row now
  wraps and the failure + diagnosis sit on a full-width
  second line. Screenshots `verify/paws-p11-*.png` (7
  files; timeline, calendar, table, pull, routines,
  verifier, approvals-a4 read by the agent).
- Still open (Phase 12, not faked as done): A14 external
  signed webhook (needs an HMAC secret + a reachability
  decision: Paws has no public URL, inbound webhooks need
  Arya's call); A20 Grok Bot import (needs a real Grok Bot
  zip sample to verify the format against; export-first is
  the fallback); A21 Telegram adapter (needs a bot token,
  a credential); wiring the A19 screen into the room send
  path (needs real agent replies); a routine scheduler that
  actually executes routines (jitter + diagnosis are the
  model, not the runner); pull to a real device (needs a
  trusted host + Tailscale, `--plain` PR still stopped).
  Phase 10 leftovers (Sebarin key + valid account, sample
  data in the live DB) unchanged.

## Phase 12 additions (23 Nov 2026): Telegram adapter (A21)

Arya 23 Nov 21:37 WIB: "bot yg sama kan gunanya buat biar
kamu bisa diskusi". Paws is a discussion endpoint for the
same bot Hermes runs (@aleistermbot), NOT a second bot.
Source: this section + `~/workspace/paws/docs/
PHASE12-AUDIT.md`. Sandbox only, NOT deployed, live DB
untouched. No FigCraft change.

- Server (`crates/paws-server/src/telegram.rs`, new):
  `TelegramConfig` (`from_env_vars` / `from_env`; env
  `PAWS_TELEGRAM_BOT_TOKEN`, `PAWS_TELEGRAM_API_BASE`
  default `https://api.telegram.org`,
  `PAWS_TELEGRAM_ALLOWED_CHATS` comma-separated; `None`
  without a token; `is_allowed(chat_id)`; the known DM
  7890561449 is always allowed), `TelegramClient`
  (`new` / `with_pool` / `from_env` / `from_env_with_pool`;
  `configured()`, `bot_username()` cached from `getMe`,
  `last_update_id()`, `linked_chats()`, `denied_chats()`,
  `status()` with NO network call, `get_me()`,
  `get_updates(offset, timeout_secs)`, `send_message
  (chat_id, text)`, `record_poll_result`,
  `advance_offset`, `link_for`, `links_snapshot`,
  `load_state_from_db` / `save_state_to_db` (migration
  017), `process_update(store, update) ->
  ProcessOutcome`, `relay_room_messages(chat_id, messages)
  -> Result<Vec<String>, String>`), `TelegramStatus`
  (configured, polling, bot_username, last_update_id,
  linked_chats, denied_chats, reachable, last_error),
  `TelegramUpdate` / `TelegramMessage` / `TelegramChat` /
  `TelegramUser` (minimal Bot API shapes), `parse_updates
  (body) -> Result<Vec<TelegramUpdate>, String>` (pure),
  `next_offset(updates) -> i64` (max + 1, 0 when empty),
  `display_name_for_chat`, `room_name_for_chat`
  ("Telegram: <nama>"), `sender_name_for_message`
  ("<nama> (Telegram)"), `is_telegram_message(sender)`,
  `TelegramChatLink` (chat_id, room_id, chat_title,
  last_relayed_message_id), `ProcessOutcome` (Skipped /
  Denied { chat_id } / Recorded { room_id, message_id,
  created_room }). Constants: `DEFAULT_API_BASE`,
  `ALLOWED_DM_CHAT_ID` (7890561449), `BOT_USERNAME`
  ("aleistermbot"), `TELEGRAM_SENDER_SUFFIX`
  (" (Telegram)"). The token never appears in a log, an
  error, or a response: `reqwest::Error` is never formatted
  (its Display carries the URL, the URL carries the token);
  errors come from fixed text, HTTP status, or Telegram's
  `description`.
- `process_update` rules: no message or empty/non-text
  message -> Skipped (offset still advances); chat outside
  the allowlist -> Denied (counted in `telegram_denied`,
  no room, no reply); allowed chat -> the "Telegram"
  project is created if missing, the room
  ("Telegram: <nama>") is created on first sight and reused
  after, the link is kept, the message is recorded with
  `add_message(room_id, "<nama> (Telegram)", text, None)`.
- `relay_room_messages` rules: resumes after
  `last_relayed_message_id` (missing cursor resumes from
  the first message); skips senders ending in
  " (Telegram)" and empty text, advancing the cursor past
  them; sends the rest in room order with `sendMessage`;
  stops at the first failure (cursor stays, retry next
  cycle). No auto-reply: only messages Arya or an agent
  actually wrote are relayed.
- Server (`crates/paws-server/src/main.rs`): `mod
  telegram`; `AppState.telegram: Arc<TelegramClient>`
  (built with `from_env_with_pool`); `ServerStore::
  process_telegram_update(client, update)`; `GET
  /api/telegram/status` (session required, no network call);
  `watch_telegram` (spawned in `main`): loads state once,
  every `PAWS_TELEGRAM_POLL_SECS` (default 30, min 5) does
  getMe-once, the `getUpdates` long-poll (timeout 30),
  `process_update` per update (broadcasts
  `telegram.received` + `message.sent` +
  `notification.created` for Recorded, warns for Denied),
  advances + persists the offset, then relays outbound
  messages for every linked chat and persists the state.
  While unconfigured the loop just sleeps.
- SQLite (`crates/paws-sqlite/migrations/
  017_telegram.sql`, new): `telegram_state` (id = 1,
  last_update_id), `telegram_chats` (chat_id PK, room_id,
  chat_title, last_relayed_message_id, updated_at),
  `telegram_denied` (chat_id PK, first_seen, last_seen,
  hits). The migration test
  `migrations_apply_on_empty_file_and_seed_matches_memory`
  now asserts all three tables exist on a fresh DB
  (regression guard: the first release build missed 017
  because `sqlx::migrate!` did not pick the new file up in
  the cached `paws-sqlite` build).
- SSE: new kind `telegram.received` (documented in
  `events.rs`); `crates/paws-app/src/app.rs` registers it
  (KINDS 17 -> 18) so the client re-fetches.
- App (`crates/paws-app/src/sync.rs`):
  `fetch_telegram_status()` (`GET /api/telegram/status`).
  Settings (`pages/settings.rs`): "Telegram
  (@aleistermbot)" row under IRIS/Sebarin/Zapsend (live
  badge Terhubung / Tidak terjangkau / Belum
  dikonfigurasi), linked/denied counts + last update id
  when configured, the same-bot note, and the handover
  warning (one consumer only; switch Hermes polling off
  first). No button here touches Hermes.
- Tests: `cargo test --workspace` green, 97 passed, 0
  failed (app 1, core 52, server 37, sqlite 7). Server 37
  = 26 Phase 11 + 11 Telegram tests in `telegram.rs`:
  config (token required, allowlist parsing, DM always
  allowed), unconfigured status without network,
  parse_updates (DM + group + missing text + ok:false +
  bad JSON), room/sender names, process_update mapping
  (project + room created once, second message reuses the
  room), process_update refuses a stranger + skips
  non-text, getMe caches the username + getUpdates parses
  (mock server), sendMessage posts the correct URL/body
  (mock server), relay sends only Arya/agent messages +
  cursor (mock server), relay failure stops and retries
  (error names the failure, never the token/URL),
  offset + links + relay cursor survive a restart through
  SQLite. `cargo check --workspace --all-targets` clean,
  zero warnings (host + wasm). `cargo build --release -p
  paws-server` exit 0, `trunk build --release` exit 0.
  Playwright `verify/paws-p12-verify.py` (scratch DB
  `/tmp/paws_p12_verify.db`, port 8184, local mock Telegram
  `verify/mock-telegram.py` on 127.0.0.1:8899, FAKE token,
  one mid-run restart) 36/36, zero page/console errors.
  Screenshots `verify/paws-p12-*.png` (3 files; settings
  without token, settings with mock, room, read by the
  agent).
- Still open (Phase 12 remainder, not faked as done): A14
  external signed webhook (needs an HMAC secret + a
  reachability decision: Paws has no public URL, inbound
  webhooks need Arya's call); A20 Grok Bot import (needs a
  real Grok Bot zip sample to verify the format against;
  export-first is the fallback); A19 screen into the room
  send path (needs real agent replies); a routine scheduler
  that actually executes routines (jitter + diagnosis are
  the model, not the runner); pull to a real device (needs
  a trusted host + Tailscale, `--plain` PR still stopped);
  the Meowlabs Project group chat id (unknown in the
  sandbox; fill `PAWS_TELEGRAM_ALLOWED_CHATS` at deploy
  time from Hermes `channel_directory.json`, otherwise
  group messages land in denied by design); live Telegram
  traffic with the real token (mock only so far).
  Phase 10 leftovers (Sebarin key + valid account, sample
  data in the live DB) unchanged.

## Phase 13 additions (23 Nov 2026): two external runners, mus + Hermes (Meow)

Arya 23 Nov 23:19 WIB: "kamu juga runnernya" lalu "kamu
dan hermes". Two external runners claim queue items, work
them, and report back through the Runner API; the Hermes
executor is the server calling the Hermes agent API.
Source: this section + `~/workspace/paws/docs/
PHASE13-AUDIT.md`, `MUS-RUNNER.md`, `HERMES-RUNNER.md`.
Sandbox only, NOT deployed, live DB untouched. No
FigCraft change.

- Core (`crates/paws-core/src/phase13.rs`, new):
  `RunnerId` (Mus / Hermes; serde "mus" / "hermes";
  `parse` also accepts "meow" for Hermes; `label()`;
  Room sender mus = "mus", Hermes = "Meow"),
  `RunnerStatus` (Active / Idle; `parse` accepts
  "active" / "idle"), `RunnerClaim` (queue_id, runner,
  claimed_at, lease_until, heartbeat_at), `RunnerRun`
  (id `run<n>` via counter `next_run_num`, queue_id,
  runner, status Running / Completed / Failed,
  started_at, finished_at, summary, error, approval_id),
  `RunnerState` (runner, status, last_seen, last_task,
  last_error; one row per runner, created on first
  heartbeat, never seeded alive), `RunnerStateView`
  (runner, display "active" / "idle" / "offline" /
  "never", last_seen, secs_ago, last_task, last_error;
  derived at read time, "offline" when the last
  heartbeat is older than `RUNNER_OFFLINE_AFTER_SECS`
  = 300 even if the last status was Active),
  `ClaimError` (NotFound / NotQueued / WrongRunner /
  AlreadyClaimed; stable `code()` + Indonesian
  `message()`), `ReportError` / `RunnerProgressError`
  (NotFound / NotClaimed / WrongRunner / NoCard),
  `ReportOutcome` (Result / Failed, parsed from
  "result" / "failed"), `RunnerApprovalRequest` (title,
  command, reason), `parse_needs_approval(text)` (a line
  starting exactly with `BUTUH PERSETUJUAN:`: rest of
  the line = title, next non-empty line = command, rest
  = reason; `None` with no marker or empty title),
  `default_run_steps()` (["Mulai", "Kerjakan", "Laporan
  hasil"]), constants `RUNNER_LEASE_SECS` = 900,
  `RUNNER_OFFLINE_AFTER_SECS` = 300, `now_unix()`.
- Core behaviour (inherent `MemoryStore` methods in
  `phase13.rs`, exposed via the `WorkspaceStore` trait):
  `claim_queue_item(queue_id, runner, now, lease_secs)`
  (reaps expired claims first; enforces the target
  runner; a live claim answers `AlreadyClaimed` with
  holder + lease; a Running item with no live claim
  answers `NotQueued`; atomic under the server store
  lock, check + flip in one `&mut self` call; on
  success queue Queued -> Running, run record started,
  linked task -> In Progress, progress card created
  directly in the task's room, activity row;
  `ClaimReceipt` { queue_id, runner, lease_until,
  task_id, room_id, progress_card_id }; room resolution
  task `related_room`, else first room of the task's
  project, else `None`); `reap_expired_claims(now)`
  (expired claim -> run Failed "lease habis", item back
  to Queued, card Interrupted, activity row; called at
  the start of every claim/queue read and by the Hermes
  watcher each tick); `touch_runner_claim` (renews lease
  / heartbeat for an in-flight run);
  `runner_heartbeat(runner, status, now)` (upserts the
  state row); `runner_status_views(now)` (both runners);
  `report_runner_result(queue_id, runner, outcome,
  summary, detail, needs_approval, now)` (only the
  claiming runner; Result = Room message from the
  runner's member name, task -> Done (or Review when an
  approval is created), queue -> Done, card all steps
  Done, run Completed, claim released; Failed = Room
  message "Gagal: ...", task -> Todo, queue -> Queued,
  card Interrupted, run Failed with error);
  `runner_progress(queue_id, runner, step_label, now)`
  (only the claiming runner; card found via the
  `runner:<queue_id>` context marker; a named Pending
  step -> In Progress, earlier In Progress -> Done;
  empty label advances one step);
  `set_queue_runner(id, Option<RunnerId>)`,
  `enqueue_linked(agent, title, task_id, runner)`,
  `delegate_task_with_runner(task_id, agent_name,
  runner)`.
- `QueueItem` (phase09.rs) gained `#[serde(default)]
  runner: Option<RunnerId>` and `task_id:
  Option<String>`; `enqueue()` delegates to
  `enqueue_linked(..., None, None)`, `delegate_task()`
  to `delegate_task_with_runner(..., None)`.
- Snapshot / persistence: `Snapshot` gained
  `runner_claims`, `runner_runs`, `runner_states` (all
  `#[serde(default)]`) and `next_run_num`; `MemoryStore`
  carries them, `snapshot()` / `from_snapshot()` round
  -trip them, `next_run_num` clamped against existing
  `run<n>` ids.
- SQLite (`crates/paws-sqlite/migrations/
  018_runner.sql`, new): `runner_claims` (queue_id PK,
  runner, claimed_at, lease_until, heartbeat_at),
  `runner_runs` (id PK, queue_id, runner, status,
  started_at, finished_at, summary, error, approval_id)
  + index `idx_runner_runs_queue`, `runner_state`
  (runner PK, status, last_seen, last_task,
  last_error); `ALTER TABLE queue_items ADD COLUMN
  runner TEXT` and `ADD COLUMN task_id TEXT`. Additive
  only: a Phase 12 DB opens unchanged (old rows =
  unrouted, no task link). `COUNTER_KEYS` 22 -> 23
  (added `"next_run_num"`). The migration test asserts
  the three runner tables on a fresh DB. New test
  `phase13_runner_collections_survive_restart`
  (delegate routed to Hermes -> claim -> heartbeat ->
  progress -> report -> reopen DB, assert run
  Completed, queue Done, task Done, Hermes view
  "active").
- Server (`crates/paws-server/src/hermes.rs`, new):
  `HermesConfig::from_env_vars` (`PAWS_HERMES_API_URL`
  default `http://127.0.0.1:8642`, trailing slash
  stripped; `PAWS_HERMES_API_KEY` required, non-empty,
  else unconfigured), `HermesClient` (`from_env` /
  `from_env_vars`, `configured()`, `status()` with no
  network call, `models()` `GET /v1/models`,
  `chat(system, user)` `POST /v1/chat/completions`
  `{model: "hermes-agent", stream: false, messages:
  [system, user]}`, timeout 900s, error "Hermes timeout
  (900 detik), run tidak selesai"`),
  `hermes_system_prompt()` (honesty wrapper: do only
  what is asked, do not invent results, report failure,
  never send email/file/shell, end with `BUTUH
  PERSETUJUAN: <judul>` + command + reason when a
  sensitive action is needed),
  `hermes_task_prompt(title, description, project,
  agent)` (only the task's own data, no credentials),
  `parse_chat_response(value)` (OpenAI shape; empty
  content or an error body is an error, never empty
  success). The key lives only in memory, travels as a
  Bearer header, is never logged/returned/persisted;
  error strings never format the whole reqwest error
  (it can carry the URL). Unit tests: config needs key,
  default base URL, prompts carry task + honesty rules
  + marker, parse of ok/empty/no-choices/error shapes,
  `models()` against a one-shot loopback server (proves
  the GET path, the Bearer header, and `data[].id`
  parsing).
- Server (`crates/paws-server/src/main.rs`): `mod
  hermes`; `AppState` gains `hermes:
  Arc<HermesClient>`, `hermes_enabled:
  Arc<Mutex<bool>>` (default false, fail-closed),
  `hermes_flight:
  Arc<Mutex<Option<HermesFlight>>>` (queue_id,
  started_at, `AbortHandle`; at most one run in
  flight), `runner_token: Option<String>` (from
  `PAWS_RUNNER_TOKEN`, never logged), `runner_lease_secs:
  u64` (env `PAWS_RUNNER_LEASE_SECS`, default 900, min
  5). `ServerStore` wrappers `runner_claim` /
  `runner_report` / `runner_progress` / `runner_touch` /
  `runner_heartbeat` / `runner_reap`. Runner endpoints
  (auth: the mutating ones need the runner token,
  constant-time Bearer compare; the two reads accept a
  Paws session OR the token; without
  `PAWS_RUNNER_TOKEN` every runner endpoint answers
  503): `GET /api/runner/queue` (reaps expired first;
  pending items enriched with task title/description,
  project, room, claim info, plus requeued ids), `GET
  /api/runner/status` (both runner views + Hermes
  executor state + `runner_token_configured`, never the
  token), `POST /api/runner/heartbeat` `{runner,
  status}`, `POST /api/runner/claim` `{queue_id,
  runner}` (404 `queue_not_found` / 409
  `queue_not_queued`, `already_claimed`,
  `wrong_runner`; broadcasts `runner.claimed` +
  `queue.updated` + `progress.updated`), `POST
  /api/runner/report` `{queue_id, runner, outcome,
  summary, detail?, needs_approval?}` (400
  `bad_outcome` / `empty_summary`; 403 wrong_runner;
  409 not_claimed; broadcasts `runner.reported` +
  `message.sent` + `progress.updated` +
  `queue.updated` + `task.updated`, plus
  `state.changed` when an approval was created), `POST
  /api/runner/progress` `{queue_id, runner, step?}`
  (broadcasts `runner.progress` + `progress.updated`),
  `POST /api/runner/hermes-toggle` `{enabled}` (Paws
  session only, NOT the runner token; flips the
  executor switch). `watch_hermes` (spawned in `main`,
  tick every `PAWS_HERMES_POLL_SECS` default 30, min
  10): if a flight exists, touch its claim each tick or
  abort + report Failed past `PAWS_HERMES_MAX_RUN_SECS`
  (default 3600); if not enabled or not configured,
  skip; else probe `GET /v1/models` first (failure =
  skip the tick, error visible in status), claim the
  oldest Queued item routed to Hermes or unrouted,
  spawn a background task that calls `chat` then
  reports (summary = first line, capped 300 chars;
  detail = the rest of the answer, capped 4000 chars;
  `parse_needs_approval` applied), broadcasts events,
  clears the flight only if the queue_id still
  matches. The tick loop never awaits Hermes itself.
- SSE (`events.rs`): new kinds `runner.claimed` (new
  claim) and `runner.reported` (new or finished run);
  heartbeats emit no event (too noisy; Settings polls
  `/api/runner/status`). `app.rs` registers all three
  (KINDS 18 -> 21).
- App (`crates/paws-app/src/sync.rs`):
  `fetch_runner_status()` (`GET /api/runner/status`),
  `post_runner_hermes_toggle(enabled)` (`POST
  /api/runner/hermes-toggle`), same error-surface
  pattern as the other status fetches. Settings
  (`pages/settings.rs`): new "Agent Runner" card
  (status fetched on mount + "Perbarui" refetch; rows
  render even before the status loads or when the
  fetch fails, as "Belum pernah terlihat" /
  "Belum dikonfigurasi", never blank; mus + Hermes
  (Meow) rows with real display status, last seen,
  last task, last error; Hermes executor row with the
  real Start/Stop button + configured state + flight
  queue id; notes that mus periodic polling (cron/hook)
  is not set up yet and needs Arya's approval, and that
  the Hermes executor only calls the chat API and never
  performs side effects). Delegate (`pages/delegate.rs`):
  runner picker (Otomatis / mus / Hermes (Meow)) calling
  `delegate_task_with_runner`.
- Tests: `cargo test --workspace` green, 113 passed, 0
  failed (app 1, core 62, server 42, sqlite 8). Core 62
  = 52 prior + 10 Phase 13 (atomic/single-owner claim,
  targeted-runner enforcement, lease-expiry requeue +
  second claim, report result -> Room message + task
  Done, report failed -> requeue + task Todo, report
  with needs_approval -> Pending approval + task
  Review, progress only by claiming runner,
  heartbeat/offline display, marker parsing, snapshot
  round-trip). Server 42 = 37 prior + 1 events diff
  test (`runner.claimed` + `runner.reported`) + 4
  hermes tests (config needs key, prompts, parse,
  models against loopback). `cargo check
  --workspace --all-targets` clean, zero warnings (host
  + wasm). `cargo build --release -p paws-server` exit
  0, `trunk build --release` exit 0. Playwright
  `verify/paws-p13-verify.py` (scratch DB
  `/tmp/paws_p13_verify.db`, port 8185, local mock
  Hermes `verify/mock-hermes.py` on 127.0.0.1:8898 with
  a FAKE key, never the real Hermes, test runner token,
  one mid-run restart) 61/61, zero page/console errors
  (the deliberate 409/403 probes are filtered like the
  503 in Phase 12). Screenshots
  `verify/paws-p13-*.png` (5 files; settings without
  token, room mus claim, room mus done, settings
  hermes, room hermes, read by the agent).
- Still open (Phase 13 remainder, not faked as done):
  mus periodic polling via cron/hook (needs Arya's
  approval; do not claim it runs); a Hermes executor
  run against the real Hermes (needs the real
  `API_SERVER_KEY` in `paws.env` mode 600 + Arya
  starting it from Settings; real runs can be slow,
  the one-word probe took over 120s); the executor
  on/off switch is not persisted across server
  restarts; Phase 12 remainder unchanged.

## Phase 21 additions (30 Nov 2026): agent connections + threads (server, Fase B)

Domain + migration + store are Fase A (`crates/paws-core/src/phase21.rs`,
migration `022_phase21_agent_threads.sql`). Fase B adds the server side
(`crates/paws-server/src/agent21.rs` probe/ACP test,
`crates/paws-server/src/worktree.rs` git worktree/diff, handlers in
`crates/paws-server/src/main.rs`). Fase C adds the Leptos frontend
(routes `/`, `/dashboard`, `/majelis`, `/agents/connections`,
`/agents/connections/new`, `/threads/:id/diff`; components in
`crates/paws-app/src/components.rs`, pages in `pages/slack.rs`,
`pages/connections.rs`, `pages/thread_diff.rs`). Full audit:
`docs/PHASE21-AUDIT.md`. Not deployed, not pushed.

### Endpoints (all require a Paws session, like `/api/state`)

- `GET /api/agents/connections` — seed builtin (11) + custom, stored status.
- `POST /api/agents/connections` — custom only; body `name`, `slug`,
  `cli_command` and/or `acp_endpoint`, `default_model`. Validation is
  core `validate_custom_agent` (single-token CLI, no shell
  metacharacters; endpoint must be http(s) with a host). 400 on refusal.
- `POST /api/agents/connections/:id/test` — probe (`<cli> --version`,
  10 s) then ACP handshake over stdio (`initialize` protocolVersion 1,
  then `session/new`; never `session/prompt`). Success stores
  `Connected` + `last_checked`; anything else stores `Unknown` + the
  short reason as `login_hint`. `--version` alone never claims
  `Connected`: no builtin agent has a verified login/status command.
- `POST /api/agents/connections/:id/delete` — custom only; 409 for
  builtin or for a connection with live threads.
- `GET /api/threads`, `POST /api/threads` — body `channel_room_id`,
  `project_id`, `agent_id` (slug, builtin or `custom:<slug>`), `title`,
  optional `repo_path` (else env `PAWS_PROJECT_REPO`). A non-git
  `repo_path` is 400 before the row exists. With a repo, the worktree
  is created at `<PAWS_WORKTREE_ROOT>/<thread-id>` (default
  `./data/worktrees`) on branch `agent/<slug>-<thread-id>`; a worktree failure is
  reported as `worktree_error` and the thread stays chat-only.
  Two threads of one agent get different branches, so each has
  its own worktree and they can run in parallel.
- `GET /api/threads/:id` — thread + turns.
- `POST /api/threads/:id/handoff` — body `agent_id`; recorded on the
  thread, branch/turns stay.
- `PATCH /api/threads/:id/mode` — body `mode` (`AskFirst`/`Bypass`).
- `GET /api/threads/:id/diff?turn=N&tab=turn|all` — without a repo:
  `{"repo_linked": false}`. `tab=all` is `git status --porcelain` of
  the worktree; `tab=turn` (default, latest turn) is
  `git diff <base>..<head>` + numstat numbers. Unknown commit ranges
  are 502, never an invented diff.
- `POST /api/threads/:id/turns/:n/approve` /
  `POST /api/threads/:id/turns/:n/reject` — only from PendingReview
  (409 when decided or unknown turn is 404). The turn and the
  Approvals-queue item `ap-thread-<thread>-<turn>` are decided
  together in one store call; a queue decision in the opposite
  direction refuses with 409.
- `POST /api/threads/:id/ship` — gated by core `can_ship_thread`
  (AskFirst needs >= 1 turn, all Approved; Bypass ships without
  approval): closed gate is 409 `ship_gate`, no repo is 409.
  With a repo: commit pending changes, `git push -u origin <branch>`,
  `gh pr create`. Missing/unlogged `gh` is 503, never a fake PR.
  On success the thread becomes Done and the PR URL is returned.

### SSE kinds (Phase 21, all registered in `app.rs` KINDS)

- `agent.connected` — a connection's status became Connected.
- `thread.updated` — a thread was created or changed (not a mode flip).
- `diff.ready` — a turn was recorded or its review status changed.
- `approval.mode` — a thread's approval mode changed.

## Phase 22 additions (30 Nov 2026): real agent turn execution

Runner + endpoint + frontend are Phase 22
(`crates/paws-server/src/agent22.rs`,
`crates/paws-server/tests/agent22.rs`,
`verify/paws-p22-verify.py`, `ThreadTurn.prompt` in
`crates/paws-core/src/phase21.rs`, migration
`023_phase22_turn_prompt.sql`). Full audit:
`docs/PHASE22-AUDIT.md`. Not deployed, not pushed.

### Endpoint (requires a Paws session, like `/api/state`)

- `POST /api/threads/:id/turns` — body `{prompt}`. Prompt must be
  non-empty and at most 20,000 chars (400 otherwise, never silently
  truncated). The thread must exist (404) and be `Active` (409 if
  Done/Archived). The thread's agent connection must exist and have
  status `Connected` (409 with the status label, "Jalankan Uji
  sambungan dulu" if not); `cli_command` must be present (409); the
  thread must have a `worktree_path` (409 for chat-only threads).
  `try_start_turn` claims the next turn number under the store lock:
  a running turn is 409 ("turn N sedang berjalan"), a thread at
  `max_turns` (5) is 409. The runner spawns the CLI in the worktree
  (ACP `initialize` protocolVersion 1, `session/new`, then
  `session/prompt` with one text block), streams progress via SSE,
  and on success checkpoints (`git commit`, author
  `Paws <paws@meowlabs.id>`) and diffs `base..head` for real numbers.
  Response 200: `{ok, turn, turn_id, stop_reason, files_changed,
  added, removed, status: "PendingReview"}`. A turn is recorded only
  when the prompt answer arrives with a `stopReason` (`end_turn`,
  `max_tokens`, `max_turn_requests`, `refusal`); a timeout is 504
  ("agent tidak menjawab dalam N detik; turn tidak dicatat"), an
  agent JSON-RPC error is 502, and neither records a turn. A failed
  checkpoint still records the turn (the agent did run) with no head
  commit. A no-change run records head = base (clean empty diff).
  The summary is the agent text's first line (max 200 chars), or
  `Turn selesai (stopReason: X)`; non-`end_turn` reasons append
  `(stop: X)`. The running flag is cleared on every exit path.
  Timeout: `PAWS_TURN_TIMEOUT_SECS` (default 600 s); the child is
  killed and waited on every exit path (no zombies).
- `GET /api/threads/:id` now also returns `running_turn`
  (`null` when idle) on the thread, and each turn carries its
  `prompt` verbatim.

### Runner rules (ACP, `agent22.rs`)

- Progress notifications (`session/update`) become `turn.progress`
  events: `agent_message_chunk` / `agent_thought_chunk` text,
  `tool_call` / `tool_call_update` as `"Tool: <title> (<status>)"`,
  `plan` entries joined. The client answers agent requests on the
  spot: `fs/read_text_file` / `fs/write_text_file` confined to the
  worktree cwd by canonicalization (reads outside are answered with
  an error, the content never reaches the agent);
  `session/request_permission` is refused by default (picks a
  `reject_once` option when offered, else the `cancelled` outcome);
  everything else is -32601. `initialize` advertises
  `fs: {readTextFile: true, writeTextFile: true}, terminal: false`
  (deliberately different from the Phase 21 probe, which advertised
  `terminal: true`). The agent process runs as the same OS user as
  the server; the `fs/*` confinement binds only requests routed
  through the client, it is NOT a sandbox around the agent process.
  Bypass mode applies only to diff approval, never to skip execution.

### SSE kinds (Phase 22, added to `app.rs` KINDS, 29 -> 32)

- `turn.started` — a turn started running (title: first 120 chars
  of the prompt).
- `turn.progress` — streamed agent text/activity (title: latest
  chunk, max 500 chars).
- `turn.failed` — the agent failed or timed out (title: fixed
  message, not the reason).
- `diff.ready` (Phase 21) also fires when the turn is recorded.
