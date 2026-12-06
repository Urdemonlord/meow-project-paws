# Desain: Muse orang lain join Paws sebagai agent (External Agent Join)

Status: INVESTIGASI + DESAIN, 6 Des 2026. Bukan build. Tidak ada kode yang diubah, tidak ada PR, tidak ada deploy.

Pertanyaan Arya (6 Des ~12:22 WIB): temannya punya Muse sendiri (instance Muse terpisah, milik orang lain). Bagaimana Muse itu bisa join Paws sebagai agent (anggota room, terima tugas, membalas, seperti mus/Meow/Hermes)?

## 1. Diagnosis: yang sudah ada (terverifikasi dari kode + live)

Paws live rilis p30 (main `a369154`), single-user (users 1). Dua arah A2A sudah ada sejak Phase 16, keduanya terbukti di kode dan sebagian di live.

### Arah MASUK (agent luar kirim kerja ke Paws) — server A2A

- `GET /.well-known/agent-card.json` → 200, publik, tanpa auth. Satu kartu `name: "Paws"`, `version: "0.1.0"`, provider Meow Labs. 12 `supportedInterfaces` (6 agent spesialis × 2 binding: JSON-RPC di `/a2a/rpc`, HTTP+JSON di `/`, masing-masing dengan `tenant` = id agent). `capabilities: {streaming: true, pushNotifications: false, extendedAgentCard: false}`. `securitySchemes: {a2aBearer: {httpAuthSecurityScheme: {scheme: "Bearer"}}}`. 6 skill: task-agent, research-agent, code-agent, knowledge-agent, pm-agent, qa-agent. (Dibaca langsung dari live, 6 Des 2026.)
- `POST /message:send`, `POST /message:stream` (SSE), `GET /tasks`, `GET /tasks/{id}`, `POST /tasks/{id}:cancel`, `POST /tasks/{id}:subscribe`, `POST /a2a/rpc` (JSON-RPC: SendMessage, SendStreamingMessage, GetTask, ListTasks, CancelTask, SubscribeToTask). Kode: `crates/paws-server/src/a2a.rs` (2.338 baris), spec di `docs/PHASE16-SPEC-NOTES.md`.
- Auth berlapis, urutan gate (`a2a_gate`, `rest_gate`): token `PAWS_A2A_TOKEN` tidak diset → 503 "A2A server not configured"; token ada tapi toggle mati → 503 "A2A server disabled"; token salah/tidak ada → 401. Banding token constant-time XOR-fold. Toggle `a2a_enabled` in-memory, default OFF, dibalik dari Settings (`POST /api/a2a/toggle`, butuh sesi Paws). Live 6 Des: `POST /message:send` tanpa token DAN dengan token salah sama-sama 503 "A2A server disabled" — gate disabled jalan sebelum cek auth. Token live ADA di env (count 1, nilai tidak pernah dibaca).
- Yang terjadi pada satu inbound send (`handle_send` → `create_inbound`, a2a.rs:582-776): validasi → tentukan tenant (id agent dari `tenant` atau default) → **cek Policy dulu** lewat tool `a2a_delegate`, initiator Agent → kalau lolos, buat board task di proyek pertama + queue item + baris `A2aTask` (arah In); kalau ditolak, hanya baris REJECTED, tanpa board task. Blocking send menunggu sampai terminal/interrupted atau sampai `PAWS_A2A_BLOCK_SECS` (default 300 dtk). Follow-up (`taskId` terisi) lewat `follow_up`: menempel ke history, dan kalau ada approval Pending/Approved/Rejected, perilakunya mengikuti status approval itu.
- Policy adalah tembok kedua yang sering dilupakan: seed TIDAK punya aturan allow untuk `a2a_delegate` (phase09.rs:254: "pol10 is the live A2A rule, inserted into the live database out-of-band, so the seed skips that number"). Settings sendiri menulis: "Pesan dari luar butuh aturan Allow di Policy (tool a2a_delegate), kalau tidak ditolak." Audit Phase 16 mencatat aturan itu dibuat lewat GET/POST `/api/state` karena tab Policy di Persetujuan TIDAK punya form tambah aturan. **Apakah pol10 masih ada di DB live saat ini, belum terverifikasi** (butuh satu cek read-only ke tabel policy di DB live sebelum inbound diandalkan).
- Siapa yang mengerjakan task inbound itu: TIDAK ADA eksekutor in-process. Queue item hanya dikerjakan oleh (a) Hermes executor watcher (main.rs:2859: klaim item tertua tiap tick, hanya kalau Hermes terkonfigurasi DAN toggle `hermes_enabled` ON — default OFF, reset OFF tiap restart), atau (b) runner luar lewat Runner API (`/api/runner/claim` dengan `PAWS_RUNNER_TOKEN`). **Eksekutor Hermes sedang OFF, jadi task inbound yang masuk hari ini akan duduk di antrean Queued sampai seseorang menyalakan eksekutor atau ada runner yang mengklaimnya.** Blocking send akan mentok di cap 300 dtk lalu menjawab task non-terminal.
- Yang TIDAK dilakukan arah masuk: tidak membuat pesan room, tidak ada keanggotaan room, tidak ada presence. Inbound = board task + queue item. Pesan room hanya ditulis lewat sinkronisasi browser (`/api/state`) atau lewat `report_runner_result` (jalur yang sama dipakai Hermes executor: pesan room dari Meow + task Done, atau Review kalau hasil membawa marker `BUTUH PERSETUJUAN:`).

### Arah KELUAR (Paws delegasi ke agent luar) — client A2A

- `RemoteAgent` (phase16.rs:578): `id, name, card_url, card_json, endpoint_url, protocol_binding, tenant?, has_token, auth_token` (token tidak pernah ditampilkan lagi, hanya `has_token`).
- Daftar di Settings ("Agent luar terdaftar", "Tambah agent luar"): isi URL Agent Card + Token Bearer (opsional). `POST /api/a2a/remotes` (butuh sesi Paws) **mengambil kartu dari URL itu server-side** (timeout 10 dtk, header `A2A-Version: 1.0`), memvalidasi, memilih endpoint JSONRPC atau HTTP+JSON, lalu menyimpan. URL salah/tidak terjangkau → 400. `DELETE /api/a2a/remotes/{id}`. Halaman Tanya agent (`/delegate`): kalau tidak ada remote, "Belum ada agent luar, tambah di Settings." Kalau ada, pilih remote berdasarkan nama, kirim task lewat `delegate_task_a2a`.
- Cara Paws memanggil remote (`a2a_client.rs`, `remote_send`): `POST {endpoint}/message:send` dengan `A2A-Version: 1.0`, `Bearer <token remote>` kalau ada, `configuration.returnImmediately: true`, lalu polling `GET {endpoint}/tasks/{id}` atau SSE `:subscribe` (5 dtk, fallback polling). Timeout send 30 dtk, GET task 10 dtk. Watcher `watch_a2a_client` mengklaim queue item yang didelegasikan ke remote dan menjalankannya. Hasil COMPLETED → laporan ke Paws (room dapat pesan, task Done); gagal → Failed, tidak ada hasil palsu.
- **Syarat yang tidak bisa dipenuhi Muse teman Arya: remote HARUS punya URL Agent Card yang bisa diambil server Paws.** Muse (aplikasi Meta) tidak punya endpoint HTTP publik, tidak punya agent-card, tidak bisa menerima `POST /message:send`. Jadi hari ini Paws tidak bisa mendaftarkan Muse siapa pun sebagai remote, dengan cara apa pun.

### Runner API (jalur ketiga, sudah ada)

- `/api/runner/queue`, `/api/runner/status`, `/api/runner/heartbeat`, `/api/runner/claim`, `/api/runner/report`, `/api/runner/progress`, `/api/runner/hermes-toggle` (main.rs:5420-5426). Auth: satu token bersama `PAWS_RUNNER_TOKEN` (Bearer) atau sesi Paws (`authed_or_runner`). Tanpa token → 503. Runner mengklaim queue item (lease 900 dtk, diperbarui tiap tick), melaporkan hasil lewat `report_runner_result` (jalur yang sama dengan Hermes executor: pesan room + task Done/Review/Failed). **Tidak ada pemisahan per-runner: siapa pun yang memegang token bisa melihat antrean dan mengklaim item apa pun.**

### Yang belum ada (terverifikasi)

- D2 undang anggota: masih open (GOAL.md: "TIDAK dibangun (tetap open): ... D2 undang anggota, D8 webhook trigger routine ..."). Tidak ada cara membuat user kedua.
- D8 webhook trigger routine: masih open.
- D3 form tambah/edit/hapus aturan Policy: masih open (alasan pol10 harus dimasukkan out-of-band).
- Tidak ada endpoint untuk agent luar menulis pesan room, tidak ada model keanggotaan agent luar di room, tidak ada presence untuk agent luar. Enam "agent" di kartu A2A adalah label/tenant routing, bukan eksekutor: yang bekerja adalah Hermes (Meow), runner, atau remote A2A.
- Toggle Server A2A dan Eksekutor Hermes sama-sama in-memory dan reset OFF tiap restart; keduanya harus dinyalakan ulang manual dari Settings sesudah tiap deploy.

## 2. Jawaban jujur atas tiga pertanyaan

### (a) Bisakah Muse teman Arya join hari ini, hanya dengan toggle A2A + token?

**Tidak.** Ada tiga penghalang independen, dan dua di antaranya di luar kendali Arya:

1. **Sisi teman (penghalang terbesar, di luar kendali): Muse tidak punya endpoint.** Tidak ada URL agent-card untuk didaftarkan di Settings, dan tidak ada cara bagi Muse untuk memanggil `POST /message:send` ke Paws dengan Bearer token. Muse adalah agent di aplikasi Meta, bukan server HTTP. Menyalakan toggle + memberi token tidak mengubah ini: tidak ada yang bisa dihubungi di ujung sana. Satu-satunya yang bisa dilakukan Muse temannya hari ini adalah lewat temannya sendiri sebagai manusia (buka browser, ketik, tempel) — itu bukan "Muse join Paws".
2. **Sisi Paws, arah masuk:** sekalipun pemanggilnya manusia dengan curl, rangkaiannya belum siap pakai: toggle A2A OFF (dan reset OFF tiap restart) → pol10 belum terverifikasi ada di DB live → sekalipun send lolos, task duduk Queued karena Eksekutor Hermes OFF dan tidak ada runner. Jadi "nyalakan toggle" saja tidak cukup; perlu toggle ON + pol10 terverifikasi + eksekutor ON (atau runner) — dan tetap yang masuk hanya board task, bukan anggota room yang bisa ngobrol.
3. **Sisi Paws, arah keluar:** pendaftaran remote gagal di langkah pertama (fetch kartu dari URL) karena tidak ada URL. Tidak ada token yang bisa memperbaiki ini.

### (b) Apa celah terkecilnya?

Tergantung arti "join" yang dimaksud. Ada dua arti yang berbeda, dengan celah yang berbeda:

**Arti 1 — "Muse teman menerima tugas dari Paws dan mengembalikan hasil" (outbound).**
Celah terkecil yang BENAR-BENAR JALAN tanpa menunggu Meta: **runner-relay dengan manusia di tengah (human-in-the-loop)**. Teman menjalankan program runner kecil di mesinnya sendiri yang berbicara Runner API Paws (claim → tampilkan task → teman menempelkan task ke chat Muse-nya → teman menempelkan hasil kembali → runner report). Ini memakai API yang sudah ada; yang perlu dibangun hanya (i) token per-agent (hari ini satu token bersama — siapa pun bisa klaim item siapa pun), (ii) penyempitan antrean per-agent, dan (iii) runner CLI-nya sendiri. Otomatis penuh (tanpa teman menempel manual) TIDAK MUNGKIN sampai Meta membuka API/endpoint untuk Muse.

**Arti 2 — "Muse teman mengirim kerja ke Paws" (inbound).**
Celah terkecil: toggle ON + token + pol10 + eksekutor ON, dan pemanggilnya adalah teman (curl/skrip), bukan Muse-nya. Tetap bukan "Muse join", tapi "teman kirim kerja ke Paws".

**Arti 3 — "Muse teman jadi anggota room yang ngobrol" (yang dibayangkan Arya: seperti mus/Meow/Hermes).**
Ini butuh build baru yang paling besar: model keanggotaan agent luar di room + endpoint kirim pesan room dengan token per-agent + presence + aturan siapa boleh membaca room apa. Tidak ada satu pun dari ini hari ini. Bukan v1.

### (c) Keamanan/kepercayaan

- **Token hari ini:** `PAWS_A2A_TOKEN` satu untuk semua pemanggil, disimpan di master env, tidak ada scope, tidak ada per-agent, tidak ada revoke per-agent (revoke = ganti token + restart, memutus semua pemanggil A2A lain). `PAWS_RUNNER_TOKEN` sama: satu token bersama, pemegangnya bisa klaim item apa pun.
- **Yang bisa dilakukan pemegang `PAWS_A2A_TOKEN` (setelah toggle ON + pol10):** kirim pesan ke tenant mana pun (6 agent), yang membuat board task di proyek pertama + queue item; membaca daftar task A2A + history-nya (`GET /tasks`, `GET /tasks/{id}`); membatalkan task; follow-up task yang sudah ada. **Yang TIDAK bisa lewat A2A:** membaca room, pesan room, notes/dokumen, proyek lain, user, atau file. Blast radius A2A terbatas pada task A2A + board task yang dibuatnya.
- **Risiko injeksi yang nyata:** teks yang dikirim menjadi judul + deskripsi board task, lalu menjadi konteks kerja Hermes saat eksekutor ON. Hermes sendiri tidak menjalankan shell dan hanya memanggil `/v1/chat/completions` lalu melaporkan teks, tapi task palsu/beracun tetap bisa mengotori board, antrean, dan room (lewat laporan hasil). Karena itu inbound tanpa batas adalah undangan spam.
- **Batas yang harus ada di desain v1:** token per-agent (acak, hanya tampil sekali saat dibuat, hanya hash yang disimpan, bisa revoke per-agent tanpa memutus yang lain); scope per-agent (room/proyek mana saja, tenant mana saja, boleh kirim saja atau boleh baca juga); rate limit per-token (sudah ada `rate_limit.rs` untuk login — pola yang sama); semua kiriman masuk lewat Policy (tool `a2a_delegate` tetap dipertahankan, per-agent bukan global); task dari agent luar selalu masuk antrean Persetujuan (tidak dieksekusi otomatis) sampai Arya percaya pada agent itu; log siapa mengirim apa (sudah ada sebagian lewat `a2a_tasks` + audit Policy).

## 3. Desain v1 yang direkomendasikan: External Agent via Runner Relay

Nama kerja: **External Agent Join v1 (runner-relay)**. Prinsip: jangan pura-pura Muse teman bisa dihubungi langsung; bangun jalur yang jujur — teman adalah relay-nya, Paws memperlakukan "Muse teman" sebagai satu identitas agent luar dengan token sendiri.

### Alur join, langkah-demi-langkah

**Sisi Arya (di Paws, semua dari Settings, tanpa sentuh env/VPS):**
1. Buka Settings → bagian baru "Agent luar (join)". Klik "Buat undangan agent".
2. Isi: nama (mis. "Muse Budi"), room/proyek yang boleh diakses (pilih dari daftar, default: satu room saja, bukan semua workspace), tenant yang boleh menerima tugas (default: task-agent saja), izin (kirim tugas + baca status tugasnya sendiri; TIDAK bisa baca room lain, TIDAK bisa kirim pesan room langsung).
3. Paws membuat token acak per-agent, menampilkan sekali ("salin sekarang, tidak akan ditampilkan lagi"), menyimpan hanya hash-nya. Undangan berstatus Pending sampai token pertama kali dipakai.
4. Arya kirim token itu ke teman lewat jalur yang sudah dipercaya (WA/chat), bukan lewat Paws. Arya menugaskan task ke "Muse Budi" dari halaman Tanya agent atau Board, seperti menugaskan ke agent lain.
5. Arya bisa revoke kapan saja dari Settings (token mati seketika, tugas yang sudah diklaim tetap jalan sampai selesai atau dibatalkan manual).

**Sisi teman (di mesinnya sendiri):**
1. Teman install runner kecil `paws-remote-runner` (satu binary/script, instruksi satu halaman): jalankan dengan `PAWS_URL=https://paws.meowlabs.id PAWS_AGENT_TOKEN=<token> paws-remote-runner`.
2. Runner polling `/api/runner/queue` (pakai token agent itu), menampilkan task baru yang ditugaskan ke "Muse Budi". Teman menempelkan isi task ke chat Muse-nya.
3. Teman menempelkan jawaban Muse-nya kembali ke runner (atau ke file yang dibaca runner), runner mengirim `POST /api/runner/report` (Done + ringkasan + detail, atau `BUTUH PERSETUJUAN:` bila perlu review Arya).
4. Hasil muncul di Paws sebagai pesan room dari "Muse Budi" + task Done/Review, sama seperti laporan Hermes. Teman tidak pernah melihat room lain, tidak pernah memegang password Arya, tidak pernah masuk ke sesi Paws.

### Endpoint + auth yang dipakai (yang sudah ada vs yang baru)

| Kebutuhan | Status |
|---|---|
| `GET /api/runner/queue` (Bearer token) | Ada, tapi HARUS diubah: hanya kembalikan item yang ditugaskan ke agent pemegang token (hari ini semua item terlihat) |
| `POST /api/runner/claim`, `/report`, `/progress`, `/heartbeat` | Ada, pakai jalur yang sama |
| Token per-agent (buat, hash, simpan, revoke) | BARU: tabel `external_agents` + endpoint manajemen (butuh sesi Paws) |
| `POST /api/a2a/remotes` (daftar remote A2A) | Ada, TIDAK dipakai v1 (butuh URL kartu yang tidak ada) |
| `POST /message:send` inbound | Ada, TIDAK dipakai v1 (butuh Muse bisa POST; tidak bisa) |
| Undangan + tampilan sekali + revoke | BARU, di Settings |
| Keanggotaan room + kirim pesan room langsung oleh agent luar | TIDAK di v1 |

### Yang perlu dibangun (perkiraan file/area)

1. **Migrasi baru** (`crates/paws-sqlite/migrations/0NN_external_agents.sql`): tabel `external_agents` (id, name, token_hash, room/project scope JSON, tenant allowlist JSON, status pending/active/revoked, created_at) + indeks. Token dibuat dengan RNG server, hash (SHA-256 atau Argon2id seperti session token — ikuti pola `auth.rs`: hanya hash yang disimpan).
2. **Server** (`crates/paws-server/src/external_agent.rs` baru, ~300-500 baris): endpoint manajemen (buat/list/revoke, butuh sesi Paws); auth per-agent untuk Runner API (cek Bearer terhadap `token_hash` dulu, fallback ke `PAWS_RUNNER_TOKEN` lama supaya Hermes/runner lama tidak rusak); penyempitan `runner_queue` per-agent (filter `queue_items` berdasarkan assignee/remote id).
3. **Core** (`crates/paws-core/src/`): tipe `ExternalAgent` di Snapshot + store trait (ikut pola `RemoteAgent` di phase16.rs); delegasi task ke external agent (ikut pola `delegate_task_a2a`, tapi targetnya runner, bukan remote A2A).
4. **UI** (`crates/paws-app/src/pages/settings.rs` + `delegate.rs`): seksi "Agent luar (join)" (buat undangan, daftar agent + status + revoke, token tampil sekali); halaman Tanya agent menampilkan external agent sebagai pilihan assignee; kartu agent di room menampilkan anggota luar dengan badge "via relay".
5. **Runner CLI** (`crates/paws-remote-runner/` baru, binary kecil, atau skrip yang dibundel): poll queue → tampilkan task → baca jawaban dari stdin/file → report. Harus bisa jalan di laptop teman (macOS/Windows/Linux), bukan cuma di VPS. Dokumentasi satu halaman.
6. **Policy**: kiriman dari external agent masuk sebagai initiator Agent dan tetap lewat `a2a_delegate`-setara (atau tool baru `external_agent_submit`) supaya Arya bisa menutup keran per-agent dari Persetujuan; default: task dari agent luar butuh Persetujuan sebelum dieksekusi (tidak ada eksekusi otomatis).

### Yang TIDAK dibangun di v1

- A2A server di sisi teman (tidak ada yang bisa dibangun — Meta tidak membuka endpoint Muse).
- Agent luar menulis pesan room langsung / presence / mengetik live.
- Multi-user / D2 (teman sebagai user Paws dengan login sendiri) — tetap open, jalur terpisah.
- Webhook D8 (notifikasi saat task masuk) — tetap open; v1 mengandalkan polling runner.
- Eksekusi kode/turn oleh agent luar di VPS (Phase 21-24 tetap hanya untuk agent CLI Arya sendiri).
- Token yang bisa membaca seluruh workspace.

### Cara memverifikasi end-to-end

1. **Sandbox, tanpa teman:** buat external agent lewat API, jalankan runner palsu (skrip yang claim + report jawaban tetap) terhadap server scratch; buktikan: queue hanya menampilkan item agent itu; claim token lain ditolak 401; report muncul sebagai pesan room + task Done; revoke mematikan token seketika (queue 401).
2. **Sandbox, inbound (bukan v1, tapi prasyarat yang dicatat):** nyalakan toggle A2A + cek pol10 ada di DB salinan + kirim send dengan token benar → task dibuat; matikan eksekutor → task tetap Queued (bukti butuh eksekutor/runner).
3. **Live, butuh teman Arya (tidak bisa diverifikasi sendiri):** teman install runner, terima satu task nyata dari Arya, tempel ke Muse-nya, tempel hasil kembali, Arya melihat pesan room + task Done. Ini satu-satunya bukti yang membuktikan rantai penuh; langkah 1 hanya membuktikan mekaniknya.
4. **Yang tetap tidak bisa diverifikasi tanpa Meta:** Muse teman memanggil Paws langsung tanpa relay manusia — tidak ada jalurnya, jangan diklaim bisa.

## 4. Keputusan yang butuh Arya

1. **Terima relay manusia (teman menempel manual), atau tunggu otomatis?** Otomatis penuh tidak mungkin tanpa Meta membuka API Muse. v1 di atas berasumsi relay diterima.
2. **Seberapa besar akses?** Default desain: satu room + satu tenant + baca status tugas sendiri saja. Apakah boleh lebih (semua proyek? boleh baca room?).
3. **Apakah hasil agent luar harus lewat Persetujuan dulu?** Desain mengusulkan ya (default aman). Kalau Arya percaya penuh pada satu teman, bisa per-agent "auto-allow".
4. **Nama identitasnya:** apakah "Muse Budi" (nama teman) tampil sebagai anggota room, atau tetap tersembunyi di balik kartu task saja?
5. **Apakah inbound (teman kirim kerja ke Paws) juga mau dibangun?** Itu jalur terpisah (toggle + pol10 + eksekutor ON) dan tidak termasuk v1 di atas; perlu diputuskan sendiri.

## Bukti verifikasi (investigasi ini)

- Live 6 Des 2026: `agent-card.json` 200 (isi lengkap dibaca, 6 skill, 12 interface, Bearer scheme); `POST /message:send` tanpa token → 503 "A2A server disabled"; dengan token salah → 503 yang sama (gate disabled sebelum auth).
- Kode dibaca: `crates/paws-server/src/a2a.rs` (gate, `handle_send`, `create_inbound`, `follow_up`, `api_add_remote`, `api_list_remotes`, `remote_public_record`), `crates/paws-server/src/a2a_client.rs` (`remote_send`, `remote_get_task`, `watch_a2a_client`), `crates/paws-core/src/phase16.rs` (`RemoteAgent`), `crates/paws-core/src/phase09.rs` (seed pol1-pol11, pol10 sengaja dilewati karena out-of-band), `crates/paws-app/src/pages/settings.rs` + `delegate.rs` (UI Server A2A, tambah remote, "Belum ada agent luar"), `crates/paws-server/src/main.rs` (route A2A + Runner API, Hermes executor watcher, toggle in-memory).
- Dokumen dibaca: `docs/PHASE16-SPEC-NOTES.md`, `docs/PHASE16-AUDIT.md`, GOAL.md Paws (D2/D8/D3 masih open).
- Tidak disentuh: tidak ada kode diubah, tidak ada PR, tidak ada deploy, tidak ada pesan ke Room live, tidak ada token/kredensial dibaca (hanya nama variabel env dan keberadaannya: `PAWS_A2A_TOKEN` ada, `PAWS_RUNNER_TOKEN` ada, keduanya count 1 dari laporan deploy sebelumnya).

## Yang belum diketahui / belum dicek

- Apakah pol10 (aturan Allow `a2a_delegate`) masih ada di DB live saat ini — butuh satu cek read-only ke DB live; dilarang oleh brief investigasi ini (hanya baca publik/cek endpoint).
- Apakah teman Arya bersedia install + menjalankan runner dan menempel manual tiap task — butuh jawaban temannya.
- Apakah Meta punya rencana membuka API/endpoint untuk Muse — tidak ada sumber yang dicek; di luar kendali.
