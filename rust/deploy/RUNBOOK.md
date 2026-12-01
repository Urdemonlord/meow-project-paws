# Paws VPS deploy — runbook (release paws-20261122)

Tarball: `releases/paws-20261122.tar.gz`, 4,684,042 bytes,
sha256 `a1893873d67917ef70517179f98b13b7279c79e914c8227255e8f25d0b2fd735`.
Binary inside: `target/release/paws-server`,
sha256 `09e59c5f9014abe32f1d266139f9a7e806dec836133880caabe237bbdc95fa2b`.
Built 22 Nov 2026 in the sandbox: cargo 1.100.0 (`cargo build --release -p paws-server`,
exit 0), trunk 0.22.2 (`trunk build --release`, exit 0). Tarball holds
`paws-server` + `dist/` only (22 entries), modes normalized with `chmod -R a+rX`
before packing. NOT uploaded anywhere yet; the upload needs its own approval.

Prerequisites (Arya's approval, one card per step as usual):
- VPS disk check first (stop if < 3 GB free).
- The three IRIS mailbox values: IRIS_MAILBOX_ID, IRIS_EMAIL,
  IRIS_MAILBOX_PASSWORD. Still not supplied. Without them the deploy still
  works, but the mail endpoints answer 503 "IRIS belum dikonfigurasi".

## Deploy steps (in order)

1. Upload the tarball with Muse remote-storage (`remote-storage upload-file
   --path ~/workspace/paws/rust/releases/paws-20261122.tar.gz`), approve the
   egress card promptly (expires ~30 min).
2. On the VPS, as meowlabs:
   `mkdir -p /home/meowlabs/paws-releases /home/meowlabs/paws-data`
   `curl -sSL "<remote-storage-url>" -o /tmp/paws-20261122.tar.gz`
   `sha256sum /tmp/paws-20261122.tar.gz` — must equal the sha256 above.
   `tar xzf /tmp/paws-20261122.tar.gz -C /home/meowlabs/paws-releases`
   This creates `/home/meowlabs/paws-releases/paws-20261122/` with
   `paws-server` + `dist/`. Do NOT build on the VPS.
3. Env file: copy `deploy/paws.env.template` to
   `/home/meowlabs/paws-releases/paws-20261122/paws.env`, fill
   PAWS_SESSION_SECRET (`openssl rand -hex 32`) and the three IRIS values,
   then `chmod 600 paws.env`. The template's placeholders must never reach
   the VPS as-is: with the IRIS values empty the server starts but mail
   stays 503.
4. Unit: copy `deploy/paws.service` to `/etc/systemd/system/paws.service`
   (needs sudo), `systemctl daemon-reload`, `systemctl enable paws.service`,
   `systemctl start paws.service`.
5. Verify: `systemctl status paws.service` active, `curl
   http://127.0.0.1:3001/api/health` 200, `curl
   http://127.0.0.1:3001/api/mail/status` 200 with `configured: true` (only
   once the IRIS values are filled; before that it reports
   `configured: false`, which is the honest state, not a failure).
6. First-run setup: the server has no DB yet, so the first browser visit
   shows `/setup` — Arya sets the founder password there. The default
   sandbox `./data/paws.db` was never created, so his true first-run setup
   is preserved. Do NOT pre-create a DB with a seed password.
7. Live login test (only after step 5 shows configured: true): open
   `/mail` in the browser, confirm the inbox lists real IRIS messages, send
   one test message, confirm it lands in IRIS Sent after the 10s undo
   window. Record the result in INTEGRATIONS.md.

## Rollback

There is no previous Paws release on the VPS yet (this is the first deploy),
so rollback is: `systemctl stop paws.service`, and the VPS returns to the
pre-Paws state. The release directory stays on disk until a newer release
has run cleanly. Once a second release exists, rollback is: stop the unit,
point the unit's WorkingDirectory + ExecStart at the previous release
directory (full `<name>-<date>` directory, never just the short name),
`daemon-reload`, start, verify health.

## What this package does NOT do

- No nginx: the server binds 127.0.0.1:3001 only. A public URL
  (paws.meowlabs.id) is a separate decision Arya deferred.
- No IRIS changes: TURNSTILE_SECRET_KEY was already removed 22 Nov
  (~00:37 WIB, backup
  `/home/meowlabs/projects/irisproject/.env.bak-20261122-0034`).
- No credential is stored in this package: the template holds placeholders
  only; the session secret is generated at deploy time.

## Still blocked

- IRIS_MAILBOX_ID, IRIS_EMAIL, IRIS_MAILBOX_PASSWORD (Arya supplies).
- Arya's approval to upload the tarball and run the deploy steps above.
