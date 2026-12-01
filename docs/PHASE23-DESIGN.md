# Fase 23 — Desain: Paws sebagai produk multi-user, akun AI per pengguna (BYO)

Ditulis 1 Des 2026, SEBELUM kode. Koreksi arah Arya 1 Des ~15:39 WIB:
bukan satu gateway 9Router bersama di VPS, bukan login CLI per agent oleh
admin. Paws dipakai ORANG LAIN; tiap pengguna menyambungkan akun AI-nya
sendiri (OAuth/API key, ala 9Router), model produknya seperti herdr dan
Orca (tool gratis/open, pengguna bawa langganan AI sendiri).

## 1. Fakta terverifikasi (bukan ringkasan lama)

### 1.1 Live di VPS (MCP read-only, 1 Des ~15:40 WIB)

- Gateway 9Router JALAN: proses PID 810167,
  `node .../9router/cli.js -p 20129 -H 127.0.0.1`, 9router 0.5.123,
  sejak 30 Nov. **Port-nya 20129, bukan 20128** (default 9Router).
  Port 20128 tidak listening; `curl 127.0.0.1:20128/v1/models` gagal.
- `https://api.meowlabs.id/v1/models` tanpa key: **HTTP 401** dalam
  0,08 detik. Gateway publik hidup dan butuh auth. Daftar model TIDAK
  bisa diverifikasi tanpa key gateway (key tidak dibaca/dicetak).
- **Semua CLI agent TIDAK ADA di PATH VPS**: claude, codex, cursor,
  opencode, kiro, pi, cursor-agent, claude-agent-acp, codex-acp, agy,
  pi-acp, semuanya MISSING. Sesuai screenshot Arya ("Perintah tidak
  ditemukan di PATH"). Node v22.22.2 + npm 11.17.0 ada.
  `~/.9router` ada (auth, bin, db, jwt-secret, launcher.pid).

### 1.2 CLI agent tidak bicara ACP seperti asumsi Fase 21/22

Fase 21/22 men-spawn perintah CLI mentah (`claude`, `codex`, ...) dan
bicara ACP stdio ke proses itu. Itu hanya terbukti melawan fake agent.
Untuk CLI sungguhan (Harness Notes, `harnessnotes.com/acp`, dicek
terhadap versi yang disebut; dikuatkan `agentrq.com/blog/which-coding-
agents-support-acp-agent-client-protocol`):

| Agent | Cara jalan sebagai ACP agent | Status |
|---|---|---|
| Claude Code | TIDAK ADA mode ACP sendiri; adapter `claude-agent-acp` (`npx @agentclientprotocol/claude-agent-acp`, claude-agent-acp 0.90.0, membundel Claude Code 2.1.296; `CLAUDE_CODE_EXECUTABLE` untuk pakai `claude` sendiri) | Adapter, bukan CLI mentah |
| Codex | TIDAK ADA mode ACP sendiri; adapter `codex-acp` (`npx -y @agentclientprotocol/codex-acp`, codex-acp 2.2.2, menjalankan `codex app-server`; `CODEX_PATH` untuk codex sendiri) | Adapter, bukan CLI mentah |
| OpenCode | Native: `opencode acp` (butuh argv `acp`; 2.0.29) | Native, argv |
| Cursor Agent | Native: `cursor-agent acp` (binary `cursor-agent`, argv `acp`) | Native, argv |
| Antigravity | Native: `agy acp` (CLI 1.5.14) | Native, argv |
| Pi | Adapter komunitas `pi-acp` (`npx -y pi-acp`, menjalankan `pi --mode rpc`; pi-acp 0.0.34, pi 0.81.0+) | Adapter komunitas |
| Kiro, Muse Code, fx | Tidak ada jalur ACP terverifikasi | Tetap None, jujur |

Konsekuensi: `AgentConnection.cli_command` satu token tanpa argv TIDAK
CUKUP. Fase 23 menambah `cli_args: Vec<String>` dan mengoreksi seed:
claude-code `claude` -> `claude-agent-acp` [], codex `codex` ->
`codex-acp` [], cursor `cursor` -> `cursor-agent` [`acp`], opencode
`opencode` -> `opencode` [`acp`], antigravity None -> `agy` [`acp`],
pi `pi` -> `pi-acp` [], kiro `kiro` -> None (tidak ada jalur ACP
terverifikasi; nilai lama mengimplikasikan jalur yang tidak ada).
`--version` pada adapter belum terverifikasi; probe tetap memakainya
sebagai sinyal "terpasang", bukan bukti login.

### 1.3 Pemetaan env per provider (hanya yang terverifikasi)

| Provider | Env yang diteruskan Paws ke proses agent | Sumber |
|---|---|---|
| Claude Code | `ANTHROPIC_BASE_URL` = base URL gateway TANPA `/v1` (Claude menambahkan `/v1/messages` sendiri); `ANTHROPIC_AUTH_TOKEN` = key (Bearer); `ANTHROPIC_MODEL` + `ANTHROPIC_DEFAULT_OPUS_MODEL` / `..._SONNET_MODEL` / `..._HAIKU_MODEL` (+ `CLAUDE_CODE_SUBAGENT_MODEL`) = model akun | GMU ORC wiki, HuggingFace docs, Nirmata, dev.to, vLLM docs (semua sepakat soal bentuk tanpa `/v1`) |
| Codex | `OPENAI_BASE_URL` = base URL DENGAN `/v1`; `OPENAI_API_KEY` = key; `CODEX_MODEL` = model akun (opsional) | inventivehq, futureagi, swato.ai docs. KONFLIK DICATAT: laporan riset 9Router bilang Codex tanpa `/v1`; panduan-panduan ini bilang pakai `/v1`. Tergantung versi Codex; Paws menyimpan base URL verbatim (tidak menambah/menghapus `/v1`), probe yang membuktikan |
| OpenCode | `ANTHROPIC_API_KEY` / `OPENAI_API_KEY` / `GOOGLE_GENERATIVE_AI_API_KEY` (sesuai provider model yang dipilih; kunci saja, tanpa base URL) | opencode.ai/docs/cli/providers (resmi): env dibaca proses server tanpa disimpan, tampil di `auth list` sebagai type `environment`. Model BUKAN lewat env (config option ACP); agent pakai model default-nya |
| Cursor, Antigravity, Pi, Kiro, Muse Code, fx | TIDAK ADA pemetaan env terverifikasi | Tetap unmapped; kartu menampilkan keadaan sebenarnya. Cursor disebut Harness Notes bisa pakai `CURSOR_API_KEY` / `--api-key`, tapi itu belum diverifikasi dari docs Cursor sendiri, jadi tidak dipakai |

Catatan penting: pewarisan env lewat adapter (claude-agent-acp /
codex-acp -> CLI anak) adalah perilaku standar proses anak, tapi BELUM
terverifikasi live dengan adapter sungguhan. Itu item verifikasi live.

### 1.4 OpenCode: akun tersimpan mengalahkan env

Dari docs resmi OpenCode: akun yang tersimpan (via `opencode auth
login`, di `~/.local/share/opencode/auth.json` atau opencode.db milik
OS user server) LEBIH DIDAHULUKAN daripada koneksi env untuk provider
yang sama. Artinya: env per user dari Paws hanya berlaku kalau OS user
server (`meowlabs`) tidak punya akun tersimpan untuk provider itu.
Ini batasan yang dicatat di UI dan audit, bukan disembunyikan.

## 2. Temuan arsitektur (apa yang TIDAK bisa mendukung model ini hari ini)

1. **Paws single-user.** `crates/paws-server/src/auth.rs`: "There
   are no roles yet: every logged-in session is the founder." Tidak
   ada endpoint invite (D2 masih terbuka); `/setup` menutup sesudah
   user pertama ada. `create_user` ada sebagai fungsi, tapi tidak ada
   jalur membuat user kedua. Akun AI per user dikunci oleh `username`
   dan bekerja untuk founder hari ini; user kedua belum bisa dibuat
   sampai D2 (invite) dibangun. BUKAN bagian Fase 23.
2. **Snapshot menyinkronkan SELURUH workspace ke semua browser
   login** (`/api/state`, `merge_server_created`). Kredensial per user
   TIDAK BOLEH masuk Snapshot. Mereka tinggal di tabel server-side
   (`user_ai_accounts`) yang diakses langsung lewat `SqlitePool`
   seperti `users`/`sessions` di auth.rs, tidak pernah diserialisasi
   ke klien. Endpoint akun mengembalikan hanya field non-rahasia.
3. **Proses agent jalan sebagai OS user yang sama dengan server**
   (`agent22.rs` module docs sudah menyatakan ini). Proses agent bisa
   membaca file DB SQLite dan file kunci di disk. Maka enkripsi
   at-rest melindungi dari PENCURIAN FILE DB saja, BUKAN dari proses
   agent yang jahat/rusak. Isolasi per user yang sesungguhnya butuh
   OS user per pengguna, container, atau runner ter-sandbox. Itu
   perubahan besar, DILAPORKAN di sini, tidak dibangun di Fase 23.
   Ancaman yang DITUTUP Fase 23: user Paws lain membaca tokenmu lewat
   API/UI/snapshot/log. Ancaman yang TIDAK ditutup: proses agent
   membaca file server.
4. **Status koneksi tersimpan bersifat global, bukan per user.**
   `AgentConnection.status` satu nilai untuk semua user. Di Fase 23
   status itu berarti "adapter terverifikasi jalan" (oleh siapa pun
   yang menguji), sementara "akun kamu" adalah state terpisah per
   user dari endpoint akun. Turn dijaga dua lapis: status Connected
   (adapter) DAN akun pemanggil ada. Kartu UI menampilkan keduanya.
5. **OAuth TIDAK dibangun di Fase 23.** Hanya API key. Alur OAuth
   (login browser / device code per user, per provider) butuh alur
   interaktif + registrasi OAuth app per provider; tidak bisa
   diselesaikan headless di sandbox. Akun langganan Claude Code
   (OAuth claude.ai) dan login ChatGPT Codex tetap "login di VPS"
   sampai ada alur OAuth. Yang didukung: API key provider (jalur
   yang patuh untuk Claude: Claude Console API key) atau key gateway
   sendiri (mis. 9Router milik user itu sendiri).

## 3. Desain Fase 23

### 3.1 Model data (baru, `crates/paws-core/src/phase23.rs`)

- `AiProvider`: `ClaudeCode | Codex | Opencode` (hanya yang punya
  pemetaan env terverifikasi). `ExternalAgentId::ai_provider()`:
  claude-code -> ClaudeCode, codex -> Codex, opencode -> Opencode,
  sisanya None.
- `UserAiAccount` (non-rahasia, yang dikirim ke klien): `id`
  (`uaa-<n>`), `username` (pemilik, case-insensitive seperti
  `find_user`), `provider`, `label`, `base_url: Option<String>`,
  `model: Option<String>`, `last4: String` (4 karakter terakhir key,
  untuk tampilan `....abcd`), `status` (`Unknown | Connected |
  Failed`), `last_checked: Option<i64>`, `created_at: i64`.
- Validasi (`validate_ai_account`): provider dikenal; label tidak
  kosong; key 8..4096 karakter, tanpa spasi di ujung; base_url kalau
  ada harus http(s) dengan host, tanpa whitespace; model kalau ada
  tanpa whitespace; OpenCode menolak base_url ("OpenCode tidak
  memakai base URL dari env; endpoint custom butuh opencode.json di
  server"); satu akun per (username, provider) — akun kedua provider
  sama ditolak (satu akun cukup; ganti dengan hapus + tambah lagi).
- `env_for_account(provider, base_url, api_key, model) ->
  Vec<(String, String)>`: hanya pemetaan §1.3. Base URL disimpan
  verbatim. Claude: `ANTHROPIC_BASE_URL` (apa adanya), token,
  model ke `ANTHROPIC_MODEL` + tiga `ANTHROPIC_DEFAULT_*_MODEL` +
  `CLAUDE_CODE_SUBAGENT_MODEL`. Codex: `OPENAI_BASE_URL` (apa
  adanya), token, model ke `CODEX_MODEL` (hanya kalau ada).
  OpenCode: kunci ke var provider sesuai model? TIDAK: model
  OpenCode berbentuk `provider/model`; provider diambil dari prefix
  model (`anthropic/...` -> `ANTHROPIC_API_KEY`, `openai/...` ->
  `OPENAI_API_KEY`, `google/...` -> `GOOGLE_GENERATIVE_AI_API_KEY`);
  model tanpa prefix atau prefix tak dikenal -> kunci ke
  `ANTHROPIC_API_KEY` (default OpenCode: Anthropic) dan dicatat di
  hint. Ini satu-satunya tebakan yang diizinkan, dan dicatat sebagai
  tebakan, bukan fakta.
- `acp_command(agent_id) -> Option<(&'static str, &'static [&'static str])>`:
  tabel §1.2. Dipakai seed + probe + runner.

### 3.2 `AgentConnection.cli_args`

- Field baru `cli_args: Vec<String>` (`#[serde(default)]`), seed
  dari `acp_command` (§1.2), migrasi 024 kolom `cli_args_json`
  (`'[]'` default), SELECT/INSERT sqlite diperbarui.
- `add_agent_connection` menerima `cli_args` opsional (form: satu
  input teks, token dipisah spasi, tiap token divalidasi tanpa
  karakter shell seperti `cli_command`).
- Probe (`agent21.rs`) dan runner (`agent22.rs`) menerima `argv:
  &[String]` + `extra_env: &[(String, String)]`; spawn
  `Command::new(cli).args(argv).envs(extra_env)`. Probe `--version`
  tetap memakai `cli_command` saja (tanpa argv).

### 3.3 Penyimpanan rahasia (`crates/paws-server/src/user_ai.rs`)

- Tabel `user_ai_accounts` (migrasi 024): `id TEXT PK`,
  `username TEXT NOT NULL`, `provider TEXT NOT NULL`,
  `label TEXT NOT NULL`, `base_url TEXT`, `model TEXT`,
  `credential_enc TEXT NOT NULL`, `last4 TEXT NOT NULL`,
  `status TEXT NOT NULL DEFAULT 'Unknown'`, `last_checked INTEGER`,
  `created_at INTEGER NOT NULL`, `UNIQUE(username, provider)`.
  `username` disimpan dalam case asli; lookup
  `LOWER(username) = LOWER(?)`.
- Enkripsi: `ring::aead` (sudah ada di Cargo.lock sebagai dep
  transitif rustls, tanpa dep baru) ChaCha20-Poly1305, kunci 32
  byte, nonce acak 12 byte per enkripsi, format simpan
  `base64(nonce || ciphertext+tag)` di `credential_enc`. Tidak ada
  plaintext key di DB, di snapshot, di log, di error, di respons.
- Kunci (`credentials_key`): `PAWS_AI_CREDENTIALS_KEY` (SHA-256 dari
  string env, jadi panjang berapa pun diterima) else file
  `.paws_ai_credentials_key` di sebelah DB (32 byte acak, dibuat
  sekali, mode 0600, pola sama seperti `load_or_create_secret` di
  auth.rs) else TIDAK ADA kunci -> endpoint akun menjawab 503
  ("server belum punya kunci enkripsi kredensial"), fail-closed,
  tidak pernah menyimpan plaintext. Kunci dimuat sekali saat
  startup ke `AppState.credentials_key: Option<Arc<Vec<u8>>>`.
- Akses langsung via `state.pool` (seperti auth.rs), BUKAN lewat
  store/snapshot. Dekripsi hanya terjadi di dalam handler yang
  membutuhkan env (test akun, test koneksi, turn), dan plaintext
  hanya hidup di memori proses selama spawn.

### 3.4 Endpoint (baru, `main.rs`)

Semua butuh sesi login; semua di-scope ke username pemanggil.

- `GET /api/ai-accounts` -> `{accounts: [UserAiAccount]}` (milik
  pemanggil saja).
- `POST /api/ai-accounts` `{provider, label, base_url?, model?,
  api_key}` -> `{ok, id}`; 400 validasi, 409 provider sudah ada,
  503 kunci tidak tersedia. Respons TIDAK PERNAH mengembalikan key.
- `POST /api/ai-accounts/:id/test` -> `{ok, detail, status}`:
  handshake ACP dengan env akun itu terhadap koneksi builtin
  provider-nya; menyimpan status+last_checked (detail disimpan
  generik, tanpa label akun: hint snapshot tidak boleh membocorkan
  keberadaan/label akun user lain).
- `POST /api/ai-accounts/:id/delete` -> `{ok}`; hanya milik sendiri
  (id orang lain -> 404, bukan 403, supaya tidak membocorkan
  keberadaan).
- Perubahan handler lama:
  - `test_connection_handler`: resolve akun pemanggil untuk provider
    koneksi itu; provider terpeta + tidak ada akun -> gagal cepat
    "Belum ada akun AI untuk <provider> — sambungkan dulu di Akun AI
    kamu"; ada akun -> handshake dengan env akun; provider tak
    terpeta -> handshake tanpa env (adapter saja), hint jujur.
  - `run_thread_turn`: sesudah gate Connected, resolve akun
    pemanggil; tidak ada akun (provider terpeta) -> 409
    "sambungkan akun AI kamu dulu"; provider tak terpeta
    BUILTIN -> 409 "agent ini belum mendukung akun per user;
    butuh login di VPS". Agent CUSTOM dikecualikan: auth-nya
    hidup di CLI-nya sendiri, jadi turn jalan tanpa env
    tambahan seperti Fase 22 (koreksi 1 Des 2026: draf awal
    mem-409 custom juga, mematahkan 3 tes integrasi agent22
    dan fitur turn custom agent).
    Env diteruskan ke `run_turn`.

### 3.5 UI (`pages/connections.rs`, `components.rs`)

- Judul halaman tetap "Sambungan Agent"; subjudul berubah: "Akun AI
  kamu yang menjalankan agent. Paws tidak menyediakan AI; tiap
  pengguna membawa akunnya sendiri."
- Seksi baru "Akun AI kamu" di atas grid: daftar akun milik user
  (provider, label, model, `....last4`, status, tombol Uji + Hapus)
  + form tambah (provider select, label, base URL opsional + hint
  per provider, API key input password, model opsional + hint).
  Data dari `GET /api/ai-accounts`, BUKAN dari snapshot.
- `AgentCard` menerima akun milik user untuk provider kartu itu
  (opsional): baris akun "Akun kamu: <label> · <model>" atau "Akun
  kamu: belum tersambung — sambungkan di atas". Tombol "Sambung"
  tampil kalau status global belum Connected ATAU user belum punya
  akun untuk provider itu. Baris login lama ("Belum login · login
  di VPS dulu") diganti "Belum tersambung · sambungkan akun AI kamu"
  untuk provider terpeta; untuk provider tak terpeta tetap
  "Butuh login di VPS".
- Tidak ada key yang pernah dirender; input key type=password dan
  tidak pernah dibaca kembali dari server.

### 3.6 Keamanan (ringkasan ancaman)

- Ditutup: baca token user lain via API/UI (scope username + 404
  bukan 403); token di snapshot/sync (tabel terpisah); token di log
  (tidak pernah di-log; error dipotong; detail probe satu baris);
  token di browser (tidak pernah dikirim ke klien).
- TIDAK ditutup (dicatat jujur): proses agent membaca file server
  (DB + file kunci) karena jalan sebagai OS user yang sama (§2.3);
  akun OpenCode tersimpan mengalahkan env (§1.4); pewarisan env
  lewat adapter belum terverifikasi live (§1.3).

## 4. Yang TIDAK dibangun / belum terverifikasi

- OAuth per provider; akun langganan (Claude Pro/Max, ChatGPT)
  tanpa API key; invite user kedua / peran (D2); isolasi proses
  agent (OS user/container); instalasi adapter/CLI di VPS
  (claude-agent-acp, codex-acp, pi-acp, opencode, cursor-agent,
  agy — butuh `npm install -g` di VPS + persetujuan Arya);
  eksekusi turn nyata dengan CLI sungguhan + akun sungguhan
  (butuh key/akun Arya + repo git per proyek); daftar model live
  gateway (butuh key gateway); bentuk `/v1` Codex yang benar per
  versi; `--version` pada adapter; pewarisan env lewat adapter.
- Regresi yang harus tetap hijau: p21 (58 cek) + p22 (27 cek).
  Catatan p21: cek "Model: bawaan" == 9 dan "Belum login" di body
  harus dievaluasi ulang terhadap UI baru (teks baris login berubah
  untuk provider terpeta; cek diperbarui, bukan UI dibalik —
  pelajaran 30 Nov).

## 5. Rencana build

1. Core `phase23.rs` + `AgentConnection.cli_args` + seed koreksi.
2. Migrasi 024 + persistensi sqlite (koneksi + tabel akun).
3. `user_ai.rs` (kunci, enkripsi ring, CRUD pool).
4. `agent21.rs`/`agent22.rs` argv + env.
5. Endpoint + handler lama (test, turn).
6. UI akun + kartu.
7. Tes Rust + verify `paws-p23-verify.py` (fake adapter + fake key,
   tanpa gateway live) + regresi p21/p22.
8. Audit `PHASE23-AUDIT.md` + entri GOAL.md.
