# Phase 31 Audit: External Agent Join v1 (runner-relay)

Status: SANDBOX, PR #31 OPEN (belum merge, belum deploy). 6 Des 2026.
Desain: `docs/EXTERNAL-AGENT-JOIN-DESIGN.md`. Branch PR: `feat/phase31-external-agent`, dari main `a369154` (rilis p30).
Audit ini ditulis sesudah rebuild pasca-revert + verify + regresi oleh subagent penyelesaian (koordinator sebelumnya: implementasi + verifikasi inti).

## Ringkasan

Teman Arya yang punya Muse sendiri tidak bisa didaftarkan sebagai remote A2A (Muse tidak punya endpoint HTTP / agent-card) dan tidak bisa memanggil Paws langsung. v1 memakai jalur jujur: **runner-relay dengan manusia di tengah**. Arya membuat undangan agent luar di Settings (nama + scope room + tenant + `require_approval`); server membuat satu token acak per-agent (`paws_ea_` + 64 hex, hanya hash SHA-256 yang disimpan, token tampil sekali); teman menjalankan `paws-remote-runner` di mesinnya dengan token itu, menempelkan task ke Muse-nya, menempelkan hasilnya kembali; hasil masuk sebagai pesan room dari nama agent itu dan, secara default, sebagai item Persetujuan Pending (bukan Done).

## Keputusan default yang dipakai di v1 (default desain, bukan keputusan Arya)

1. Scope: **satu room + satu tenant** (`task-agent`) + baca status tugas sendiri saja. Tidak bisa baca room lain, tidak bisa kirim pesan room langsung, tidak bisa baca workspace.
2. Hasil lewat **Persetujuan dulu** (`require_approval` default on, bisa dimatikan per-agent).
3. **Identitas nama agent** tampil di kartu task dan pesan room.
4. Badge "Via relay" **TIDAK dibuat**: Board tidak me-render info runner/remote sama sekali. Dicatat sebagai open, bukan diam-diam.
5. Token per-agent bisa **revoke per-agent** tanpa memutus yang lain; revoke mematikan token seketika; agent yang dicabut tidak bisa dihidupkan lagi (undangan baru = token baru).

## File yang berubah (21 file, vs main `a369154` — hitungan lama 18 salah, 12 diubah + 9 baru)

Baru: `crates/paws-core/src/phase31.rs`, `crates/paws-server/src/external_agent.rs`, `crates/paws-sqlite/migrations/027_phase31_external_agents.sql`, `crates/paws-remote-runner/` (`Cargo.toml`, `src/main.rs`), `verify/paws-p31-verify.py`, `docs/REMOTE-RUNNER.md` (dokumen runner satu halaman), `docs/PHASE31-EXTERNAL-AGENT-AUDIT.md` (audit ini), `docs/EXTERNAL-AGENT-JOIN-DESIGN.md` (desain v1 yang dirujuk `phase31.rs`).
Diubah: `Cargo.toml` (+ member runner), `Cargo.lock` (+ paket runner), `crates/paws-core/src/lib.rs`, `crates/paws-core/src/phase13.rs` (`RunnerId::External`, penolakan `WrongRunner` untuk claim mus/Hermes), `crates/paws-sqlite/src/lib.rs` (counter `next_external_agent_num`, mapping baris 027), `crates/paws-server/src/main.rs` (endpoint manajemen + penyempitan runner queue/claim/report/progress per-agent), `crates/paws-server/src/rate_limit.rs` (`KeyRateLimiter`: 5 gagal/60 dtk per hash token), `crates/paws-server/src/a2a.rs`, `crates/paws-server/src/a2a_client.rs` (state tes + limiter), `crates/paws-app/src/sync.rs`, `crates/paws-app/src/pages/settings.rs` (seksi "Agent luar (join)": buat undangan, token tampil sekali, daftar + revoke), `crates/paws-app/src/pages/delegate.rs` (pilihan assignee relay).

Tidak termasuk: PR #29 Secure cookie tetap OPEN terpisah (branch `feat/secure-session-cookie`, head `9f488ae`), tidak disentuh. `main.rs`/`auth.rs` lokal dipulihkan ke origin/main oleh koordinator sebelumnya; bukti di sandbox: `auth.rs` tanpa flag `Secure` (komentar eksplisit "No `Secure` flag") dan `main.rs` masih memuat rate limiting PR #28 (`mod rate_limit`, `login_limiter`/`setup_limiter`). Byte-identik tidak bisa dibuktikan di sandbox (tidak ada checkout git lokal); diff final di VPS adalah buktinya.

## Verifikasi

| Cek | Hasil | Keterangan |
|---|---|---|
| `cargo check --workspace --all-targets` + wasm | 0 warning | Koordinator sebelumnya, sumber tidak berubah sesudahnya |
| `cargo test --workspace` | 327 passed, 0 failed | Koordinator sebelumnya (baseline p30 stripped 301; delta +26 = +15 tes baru + 11 tes Telegram yang memang tidak ada di salinan stripped p30). Tidak diulang oleh subagent penyelesaian: sumber tidak berubah sejak run itu |
| `trunk build --release` | exit 0 | Koordinator sebelumnya; `dist/` ada (wasm + JS + CSS) |
| `cargo build --release -p paws-server` pasca-revert | exit 0, 3m21s | Subagent penyelesaian, 6 Des ~14:00 WIB; binary baru 11.406.000 byte (06:59 UTC), beda dari binary lama 11.419.264 byte (06:47 UTC) |
| `cargo build --release -p paws-remote-runner` | exit 0 | Koordinator sebelumnya; binary 3.357.784 byte (06:41 UTC) |
| `verify/paws-p31-verify.py` pasca-rebuild | **50/50** | Subagent penyelesaian, log `/tmp/p31-verify2.log` |
| Regresi p21 | **58/58** | Log `/tmp/p31-regress-p21.log`, skrip tidak diubah |
| Regresi p22 | **27/27** | Log `/tmp/p31-regress-p22.log`, skrip tidak diubah |
| Regresi p23 | **40/40** | Log `/tmp/p31-regress-p23.log`, skrip tidak diubah |
| Regresi p24 | **54/54** | Log `/tmp/p31-regress-p24.log`, skrip tidak diubah |

Verify p31 mencakup (server scratch port 8196, DB scratch, tanpa `PAWS_RUNNER_TOKEN`): undangan + token tampil sekali + record publik tanpa token/hash; token salah 401, tanpa token 503, 5x salah lalu 429 dan token benar tetap jalan; delegasi ke agent relay; agent kedua antrean kosong + claim/report item agent lain 404; runner biner asli claim + report (Review + Pending Persetujuan + pesan room dari nama agent + audit Permitted `external_agent_submit`); aturan Policy Deny → report 403 `policy_refused`, task tetap In Progress, audit Refused; agent tanpa approval → Done langsung; revoke → queue + claim 401 seketika; byte DB tanpa token mentah (hash tersimpan, hanya hash); `/api/state` tanpa token maupun hash; token-once hilang sesudah navigasi; UI Settings + 0 page/console error + 0 failed non-API response.

## Bukti keamanan (dari verify 50/50 + kode)

- Token salah → 401; tanpa token → 503; 5 percobaan gagal pada satu hash → 429, token benar lain tidak ikut terkunci (limiter per-hash, bukan per-IP).
- Antrean disaring server-side per-agent: agent lain melihat antrean kosong; claim/report/progress item agent lain → 404 (bahkan keberadaannya tidak terkonfirmasi).
- Perbandingan hash constant-time (XOR-fold, tanpa early exit), sama seperti `a2a::valid_bearer_token`.
- Token mentah tidak ada di byte DB, tidak ada di `/api/state`, tidak ada di snapshot (`#[serde(skip)]`); `merge_server_created` menjaga hash server supaya push basi tidak menghapus hash atau menghidupkan lagi agent yang dicabut.
- Kiriman hasil lewat Policy tool `external_agent_submit` (initiator Agent, diaudit): aturan Deny yang cocok atau flag approval menolak kiriman (403 `policy_refused`, terbukti di verify).
- Scope ditegakkan dua kali: saat delegasi (tenant harus di allowlist, room task harus di scope, fail-closed) dan saat baca antrean.
- Legacy tidak rusak: token bersama `PAWS_RUNNER_TOKEN` lama + sesi Paws tetap jalur `Legacy` dengan perilaku lama; watcher Hermes (hanya `None`/`Hermes`) dan watcher A2A (hanya `A2a`) tidak pernah menyentuh item external; claim mus/Hermes atas item external ditolak `WrongRunner` oleh core.
- Satu-satunya token mentah yang pernah ada: respons create sekali + konfigurasi runner teman. Tidak pernah masuk laporan/chat/log.

## Bug-injection (bukti ceknya hidup)

Koordinator sebelumnya: injeksi bug di lookup token → verify merah 42/50 → revert di source. Subagent penyelesaian mengulang buktinya tanpa sengaja: run verify pertama terhadap binary lama (06:47 UTC, hasil build injeksi) memberi **42/50** dengan tanda persis bug injeksi (token salah diterima 200, tidak ada 401/429, agent kedua melihat + bisa claim item agent pertama). Source sudah kembali (`external_agent.rs:147` `find(|a| hashes_equal(&a.token_hash, &lookup_hash))`, `hashes_equal` XOR-fold di baris 85). Sesudah rebuild release dari source yang sudah revert → **50/50**. Jadi cek verify membedakan binary benar dan binary injeksi, dan binary yang sekarang di `target/release` adalah hasil build source revert.

## Insiden kuota disk saat rebuild (6 Des ~13:52 WIB)

Rebuild pertama gagal: `rustc-LLVM ERROR: IO failure on output stream: Disk quota exceeded` (os error 122) di akhir link, padahal `df` menunjukkan 38G free (150G, 75%). Diagnosis: kuota subvolume btrfs `/home/hatch` habis, bukan disk penuh — terbukti: `touch` file 0-byte di mana pun di bawah `/home/hatch` gagal dengan EDQUOT yang sama, sementara tulis 100MB ke `/var/tmp` (tmpfs) jalan. Perbaikan minimal, mengikuti skrip cleanup mingguan yang sudah disetujui Arya (`~/workspace/scripts/disk-cleanup.sh`): `npm cache clean` (132M) + hapus `~/.cargo/registry/src` (417M, bisa diekstrak ulang dari cache `.crate`, tidak ada build jalan saat itu). Sesudahnya tulis home jalan lagi dan rebuild sukses (3m21s). Yang TIDAK disentuh: `target/debug` paws (38G menurut `du`, angka reflink) dan target dir proyek lain — penghapusannya butuh persetujuan Arya. Kuota home tetap ketat; build berikutnya bisa kena lagi.

## Penyimpangan dari desain (didokumentasikan, bukan diam-diam)

1. Badge "Via relay" tidak dibuat (lihat keputusan default 4 di atas). Board tidak me-render info runner/remote sama sekali.
2. Tidak ada perubahan pada A2A inbound (`POST /message:send`, toggle, pol10) — bukan bagian v1.

## Yang TIDAK dibangun di v1

A2A server di sisi teman, tulis pesan room langsung / presence oleh agent luar, multi-user D2, webhook D8, eksekusi kode oleh agent luar, token yang bisa membaca seluruh workspace.

## Yang belum terverifikasi

- **Rantai penuh hanya bisa dibuktikan bersama teman Arya + Muse-nya**: teman install runner, terima satu task nyata, tempel ke Muse-nya, tempel hasil kembali, Arya melihat pesan room + task Done/Review. Verify sandbox hanya membuktikan mekaniknya (runner palsu + runner biner asli dengan jawaban stdin).
- OAuth sungguhan / turn sungguhan tetap butuh login Arya (sama seperti catatan p23/p24); tidak terkait v1, tapi tetap open untuk Paws secara umum.
- Deploy live belum dilakukan (PR belum merge; deploy butuh persetujuan + migrasi 027 ke DB live).
- `cargo test --workspace` pasca-rebuild tidak diulang (sumber tidak berubah sejak run 327-pass; run penuh ~40 menit + disk ketat).
