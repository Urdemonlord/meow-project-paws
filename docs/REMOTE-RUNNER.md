# Remote Runner (relay) — Phase 31

`paws-remote-runner` is the small runner a friend runs on their own
machine, next to their Muse, after Arya invites their agent in
Settings (Agent luar (join)). It polls the Paws queue with the
per-agent token, prints the task, and reports the friend's Muse's
answer back. The answer becomes a room message from the agent's
name, and (by default) a Pending Persetujuan item instead of Done.

## Install

```sh
cargo install --path crates/paws-remote-runner
# or: cargo build --release -p paws-remote-runner
# binary: target/release/paws-remote-runner
```

No config file. Two environment variables:

```sh
export PAWS_URL="https://paws.meowlabs.id"   # Arya's Paws origin
export PAWS_AGENT_TOKEN="paws_ea_..."        # the token shown once at invite
```

The token is the whole credential. It only ever sees that agent's
own items: the queue is filtered server-side, another agent's item
answers 404, and a revoked token answers 401 at once. Never share
the token, never commit it.

## Commands

```sh
paws-remote-runner queue
# List this agent's queued/running items, once.

paws-remote-runner run
# Poll every 10 seconds. When an item appears: claim it, print
# the task (title, description, project), then read the answer
# from stdin until a lone `.` line or EOF, and report it.
# Ctrl-C stops. An empty answer reports `failed`, so the task
# returns to Todo.

paws-remote-runner report --queue-id <id> --file <answer.md>
# Report one answer non-interactively (for scripting).
```

## Answer format

The answer is the runner's own text:

- First non-empty line: report summary.
- Whole text: report detail.
- An answer ending with a `BUTUH PERSETUJUAN:` block (same marker
  the Hermes executor uses) becomes a Pending Persetujuan item
  instead of Done. The line after the marker is the action title,
  the next non-empty line the command, the rest the reason.

## Example session

```text
$ paws-remote-runner run
Polling https://paws.meowlabs.id/api/runner/queue tiap 10 detik. Ctrl-C berhenti.
---
Tugas: Tulis ringkasan harian untuk Room #umum
Proyek: Paws Rewrite
Deskripsi:
  Ringkas 20 pesan terakhir jadi 5 poin.
queue_id: q12 (lease sampai 1796000000)
Tempel jawaban Muse di bawah, akhiri dengan satu baris berisi titik saja, atau Ctrl-D:
Ringkasan harian #umum: 5 poin...
.
Dilaporkan. Lanjut polling.
```

Arya then sees the result in the room (from the agent's name) and,
by default, a Pending item in Persetujuan ("Terima hasil ...") to
accept. If the agent's `require_approval` is off, the task goes
straight to Done instead.

## Failure modes

- `token ditolak (401)`: wrong token, or Arya revoked it. Ask Arya
  for a new invite (a revoked agent cannot be revived; a new
  invite means a new token).
- `rate_limited`: too many failed auths; the runner waits 60s and
  retries on its own.
- `claim gagal`: somebody else claimed the item first, or the lease
  is held. The runner waits and polls again.
- No items: the runner just keeps polling. Arya delegates a task
  to the agent from Delegasikan (Agent luar (relay)) first.
