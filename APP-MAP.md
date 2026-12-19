# APP-MAP — Paws

Dibuat: 19 Desember 2026
Checkout: `~/workspace/paws/motion-reel`
Checkout git paling baru dari kandidat (commit 17 Desember 2026, motion). UI utama Rust/Leptos di `rust/crates/paws-app/`; route didefinisikan di `rust/crates/paws-app/src/app.rs`, shell/nav di `rust/crates/paws-app/src/components.rs`. Folder `src/` React adalah sisa lama, bukan pemilik layar di bawah.

| Layar/Route | Seksi/tombol utama | File pemilik |
|---|---|---|
| `/ (SlackShell)` | Shell ruang/channel gaya Slack, Open Dashboard | `rust/crates/paws-app/src/pages/slack.rs` |
| `/dashboard Home` | Continue Working, My Focus, Agent Activity, New project, Review approvals, Connect agent | `rust/crates/paws-app/src/pages/dashboard.rs` |
| `/projects Projects` | Daftar project, New project | `rust/crates/paws-app/src/pages/projects.rs` |
| `/archived-projects` | Project terarsip | `rust/crates/paws-app/src/pages/projects.rs` |
| `/documents Documents` | Daftar dokumen, New document | `rust/crates/paws-app/src/pages/projects.rs` |
| `/repository Repository` | Repository terhubung, thread | `rust/crates/paws-app/src/pages/projects.rs` |
| `/notifications Notifications` | Notifikasi, Mark all read | `rust/crates/paws-app/src/pages/projects.rs` |
| `/board, /list` | Redirect ke board/list project aktif | `rust/crates/paws-app/src/pages/projects.rs` |
| `/majelis` | Majelis (shell Slack) | `rust/crates/paws-app/src/pages/slack.rs` |
| `/agents/connections` | Your AI account, sambungkan provider (Claude Code/Codex/OpenCode), callback URL/device code | `rust/crates/paws-app/src/pages/connections.rs` |
| `/agents/connections/new` | Koneksi agent baru | `rust/crates/paws-app/src/pages/connections.rs` |
| `/threads/:id/diff` | Diff turn, Jalankan turn, Setujui/Reject, View Approvals | `rust/crates/paws-app/src/pages/thread_diff.rs` |
| `/login` | Login | `rust/crates/paws-app/src/auth.rs` |
| `/setup` | Setup awal | `rust/crates/paws-app/src/auth.rs` |
| `/project/:id` | Rooms, Board, Documents, Agents, Activity, Create room/task/document, Delete project | `rust/crates/paws-app/src/pages/project.rs` |
| `/project/:id/room/:room` | Pesan room, pin/search, Agent handoffs, Progress cards | `rust/crates/paws-app/src/pages/room.rs` |
| `/project/:id/board` | Kolom Todo/In Progress/Review/Done, Timeline, Table | `rust/crates/paws-app/src/pages/board.rs` |
| `/project/:id/notes` | Dokumen project, New/Create document | `rust/crates/paws-app/src/pages/notes.rs` |
| `/agents Agents` | Agent Directory, Add, Pause/Resume/Cancel, Delegate, Approvals | `rust/crates/paws-app/src/pages/agents.rs` |
| `/agents/:id` | Profil agent: Kemampuan, Tools, Instruksi, Permission, Work history, Workspace, Activity | `rust/crates/paws-app/src/pages/agent_profile.rs` |
| `/tasks Tasks` | Hand off the work, Needs you/Running/Waiting, Review approvals | `rust/crates/paws-app/src/pages/tasks.rs` |
| `/channel/:agent` | Channel agent, Send, Progress cards, Delegate a task, View profile | `rust/crates/paws-app/src/pages/channel.rs` |
| `/approvals Approvals` | Approve/Reject, Policy gateway, RULES (Allow/Deny) | `rust/crates/paws-app/src/pages/approvals.rs` |
| `/routines Routines` | ADD ROUTINE, Add routine, Active/Inactive | `rust/crates/paws-app/src/pages/routines.rs` |
| `/skills Skills` | CREATE SKILL, Memory, ADD MEMORY, Tandai Teruji/ditinjau | `rust/crates/paws-app/src/pages/skills.rs` |
| `/delegate Delegate` | Task, Choose agent, Runner, Priority, delegation log | `rust/crates/paws-app/src/pages/delegate.rs` |
| `/mail Mail` | Inbox/Sent/Draft/Sampah, Write email, Jadikan task (IRIS) | `rust/crates/paws-app/src/pages/mail.rs` |
| `/social Social` | Sebarin, Create draft, Save schedule, View in Approvals, Cancel draft | `rust/crates/paws-app/src/pages/social.rs` |
| `/transfers Transfers` | Zapsend: Create send/pull draft, Find devices, outbox/inbox | `rust/crates/paws-app/src/pages/transfers.rs` |
| `/settings Settings` | Members and roles, Permissions, Appearance, Integrations, undang anggota, agent luar | `rust/crates/paws-app/src/pages/settings.rs` |

## Backend/API (ringkas; daftar route lengkap di file pemilik)

| Route API | File pemilik |
|---|---|
| `/api/health`, `/api/setup*`, `/api/login`, `/api/logout`, `/api/me`, `/api/state`, `/api/events`, `/api/runner/*`, `/api/threads*`, `/api/policy/rules*`, `/api/ai-accounts/*` | `rust/crates/paws-server/src/main.rs` |
| `/api/mail/*` | `rust/crates/paws-server/src/iris.rs` |
| `/api/social/*` | `rust/crates/paws-server/src/sebarin.rs` |
| `/api/zapsend/*` | `rust/crates/paws-server/src/zapsend.rs` |
| `/api/telegram/status` | `rust/crates/paws-server/src/telegram.rs` |
| `/.well-known/agent-card.json`, `/a2a/rpc`, `/message:send`, `/message:stream`, `/api/a2a/*` | `rust/crates/paws-server/src/a2a.rs` |
| `/api/ai-accounts/oauth/*` | `rust/crates/paws-server/src/oauth.rs` |

Aturan: agent yang mengubah UI wajib memperbarui peta ini di perubahan yang sama.
