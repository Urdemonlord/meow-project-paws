# Fase 24 — Desain: OAuth di UI Paws ("Akun AI kamu"), contek 9Router

Ditulis 2 Des 2026, SEBELUM kode. Arahan Arya 2 Des ~04:41 WIB:
"contek 9router". Artinya desain ini TIDAK dibuat dari nol atau dari
docs provider saja, melainkan meniru cara 9Router yang sebenarnya,
dari kode sumbernya langsung (repo `decolua/9router`, MIT, dibaca
read-only 2 Des 2026, clone di `/tmp/9router`, tidak dijalankan,
tidak disalin ke Paws). Kalau ada bagian 9Router yang tidak bisa
ditiru mentah di Paws, bedanya dicatat eksplisit di §3, dan dipilih
padanan terdekat, bukan diam-diam mengubah arti.

## 1. Apa yang dibaca dari 9Router (sumber, bukan ringkasan)

Semua jalur di bawah adalah file di repo `decolua/9router`
(dibaca 2 Des 2026; nomor baris dari clone hari itu).

### 1.1 Registry provider: satu sumber konstanta OAuth

`open-sse/providers/registry/{id}.js` — tiap provider punya blok
`oauth` (kanonik; `open-sse/providers/index.js` menyuntikkannya ke
transport) dan blok `transport` (base URL + format + header).

| Provider | clientId | authorizeUrl | tokenUrl | scope | Catatan dari registry |
|---|---|---|---|---|---|
| Claude (`registry/claude.js:71-88`) | `9d1c250a-e61b-44d9-88ed-5944d1962f5e` (client publik Claude Code) | `https://claude.ai/oauth/authorize` | `https://api.anthropic.com/v1/oauth/token` | `org:create_api_key user:profile user:inference` | S256, `refreshLeadMs` 4 jam, refresh encoding JSON. Transport baseUrl `https://api.anthropic.com/v1/messages`, auth `Authorization: bearer`, beta header mengandung `oauth-2025-04-20`. Profile `https://api.anthropic.com/api/oauth/profile`, usage `https://api.anthropic.com/api/oauth/usage`. |
| Codex (`registry/codex.js:105-130`) | `app_EMoamEEZ73f0CkXaXp7hrann` (client publik Codex CLI) | `https://auth.openai.com/oauth/authorize` | `https://auth.openai.com/oauth/token` | `openid profile email offline_access` | S256, `fixedPort` 1455, `callbackPath` `/auth/callback`, extraParams `id_token_add_organizations=true`, `codex_cli_simplified_flow=true`, `originator=codex_cli_rs`. `refreshLeadMs` 10 menit, refresh encoding form, `maxRefreshAgeMs` 8 hari, `trackRefreshAt: true`. Transport baseUrl `https://chatgpt.com/backend-api/codex/responses` (BUKAN `api.openai.com`), header `originator: codex_cli_rs`. |
| Gemini CLI (`registry/gemini-cli.js:42-56` + `shared.js:114-117`) | `681255809395-oo8ft2oprdrnp9e3aqf6av3hmdib135j.apps.googleusercontent.com` / secret `[redacted: lihat registry 9Router gemini-cli.js:42-56]` (client publik Gemini CLI) | `https://accounts.google.com/o/oauth2/v2/auth` | `https://oauth2.googleapis.com/token` | `https://www.googleapis.com/auth/cloud-platform`, `.../userinfo.email`, `.../userinfo.profile` | TANPA PKCE (auth code biasa + `access_type=offline` + `prompt=consent`), refresh encoding form. Transport baseUrl `https://cloudcode-pa.googleapis.com/v1internal` (Code Assist, BUKAN `generativelanguage.googleapis.com`). `postExchange` ambil userinfo + projectId via `loadCodeAssist`. |

Komentar registry Codex (`codex.js:116-117`): "Access tokens live
~1h; a 5d lead rotated the refresh token on EVERY call — reuse of a
rotated token revokes the whole OpenAI session (account logout)."
Maka refresh Codex HANYA di dalam jendela lead, jangan tiap panggilan.

### 1.2 Mesin alur (satu pola untuk semua provider)

- `src/lib/oauth/utils/pkce.js`: `generatePKCE` — verifier 32 byte
  acak base64url, challenge `base64url(SHA256(verifier))`,
  state 32 byte acak base64url. Gemini tidak pakai PKCE (state
  saja, `crypto.randomBytes(32)`).
- `src/lib/oauth/providers/index.js` `generateAuthData`:
  provider `buildAuthUrl(config, redirectUri, state, codeChallenge)`
  lalu kembalikan `{authUrl, state, codeVerifier, codeChallenge,
  redirectUri, flowType, fixedPort, callbackPath}` ke klien browser.
  **9Router mengembalikan `codeVerifier` ke browser** (aplikasi
  lokal single-user; browser yang memegangnya sampai exchange).
- `src/lib/oauth/providers/index.js` `exchangeTokens`:
  `provider.exchangeToken(...)` lalu `provider.postExchange(tokens)`
  (opsional) lalu `provider.mapTokens(tokens, extra)`.
  - Claude (`providers/claude.js`): body JSON; code dipisah di `#`
    (`code#state`, format callback console Anthropic);
    `grant_type=authorization_code`, `client_id`,
    `redirect_uri`, `code_verifier`, `state` ikut dikirim.
  - Codex (`providers/codex.js`): body form-urlencoded;
    `mapTokens` mengekstrak email + `chatgptAccountId` /
    `chatgptPlanType` dari `id_token` (JWT), plus email dari
    access token sebagai fallback.
  - Gemini CLI (`providers/gemini-cli.js`): body form +
    `client_secret`; `postExchange` ambil userinfo
    (`userInfoUrl`) + projectId (`loadCodeAssist`, metadata
    `ideType: 9`, platform enum runtime).
- `src/app/api/oauth/[provider]/[action]/route.js`:
  `GET authorize` (kembalikan authData), `POST exchange`
  (`{code, redirectUri, codeVerifier, state}` → tukar →
  `createProviderConnection`), `GET device-code` + `POST poll`
  (alur device code), `GET start-proxy` / `poll-status` /
  `stop-proxy` (callback loopback server-side untuk codex port
  tetap 1455, trae/windsurf/zed port dinamis).
- `src/shared/components/OAuthModal.js` (UI tambah akun):
  langkah `waiting | input | success | error`. Popup otomatis
  kalau localhost; kalau remote atau popup diblokir, jatuh ke
  mode manual: tampilkan auth URL (tombol Copy), user paste
  callback URL lengkap ke input, modal parse `code`/`state`
  dari URL lalu `POST exchange`. Device-code: tampilkan
  `verification_uri` + `user_code` besar, polling `POST poll`
  sampai sukses/timeout (default 120 dtk, ikut `expires_in`
  upstream). Server-side proxy (codex): modal polling
  `poll-status` sampai `done`/`error` (±5 menit).
- `src/lib/oauth/services/{claude,codex,gemini}.js` (alur CLI):
  pola yang sama, tapi callback loopback lokal
  (`startLocalServer`, codex port tetap 1455) dan simpan via
  `POST {server}/api/cli/providers/{id}`.

### 1.3 Penyimpanan token 9Router

`src/lib/db/repos/connectionsRepo.js` `createProviderConnection`:
tabel SQLite `providerConnections`, satu baris per akun:
`id` (uuid), `provider`, `authType` (`oauth`/`apikey`/
`access_token`), `name` (auto dari email/`Account N`),
`priority` (MAX+1), `accessToken`, `refreshToken`,
`expiresAt` (ISO dari `expiresIn`), `email`, `displayName`,
`providerSpecificData` (JSON: `chatgptAccountId`,
`chatgptPlanType`, `projectId`, ...), `idToken`, `scope`,
`testStatus`. Dedup OAuth per identitas: codex cocokkan
(email + `chatgptAccountId`); provider lain (email + username).
**Token disimpan PLAINTEXT di SQLite lokal** (tidak ada
`encrypt` di `src/lib/db/`; aplikasi lokal single-user,
file DB dilindungi izin file OS). Lihat §3 butir 4: Paws
TIDAK meniru bagian ini.

### 1.4 Refresh 9Router (malas, sebelum request, bukan job)

`open-sse/services/oauthCredentialManager.js` +
`open-sse/services/tokenRefresh.js` +
`open-sse/services/tokenRefresh/providers.js`:

- `shouldRefreshCredentials`: refresh kalau
  `expiresAt - now < refreshLeadMs(provider)` (Claude 4 jam,
  Codex 10 menit, default 5 menit); PLUS refresh proaktif
  kalau provider punya `maxRefreshAgeMs` (codex 8 hari) dan
  `lastRefreshAt` sudah lebih tua dari itu.
- `refreshProviderCredentials`: kunci per koneksi
  (`withCredentialRefreshLock`, dedup refresh bersamaan);
  `mergeRefreshedCredentials` mempertahankan refresh token
  lama kalau respons tidak membawa yang baru; `expiresAt`
  dihitung ulang dari `expiresIn`; `lastRefreshAt` dicap
  untuk provider `trackRefreshAt` (codex).
- Body refresh per provider:
  - Claude: JSON `{grant_type: refresh_token, client_id,
    refresh_token}` ke tokenUrl.
  - Codex: JSON `{client_id, grant_type: refresh_token,
    refresh_token}` ke tokenUrl.
  - Google: form `{grant_type: refresh_token, refresh_token,
    client_id, client_secret}` ke tokenUrl.
- `classifyOAuthRefreshError`: `refresh_token_expired`,
  `refresh_token_reused`, `refresh_token_invalidated`,
  `invalid_grant` = permanen → akun harus login ulang
  (bukan retry). Refresh gagal sementara → `null`
  (pemanggil gagal tertutup).
- Refresh dipicu LAZILY sebelum request yang memakai
  kredensial itu; tidak ada background job refresh.

### 1.5 Routing 9Router (yang TIDAK dipakai Paws)

Klien menunjuk base URL ke proxy 9Router
(`http://localhost:20128/v1`, di VPS Arya port 20129) dan
menyebut model `prefix/model` (`cc/...`, `cx/...`, `gc/...`).
9Router memetakan prefix ke provider, me-refresh token bila
perlu, lalu meneruskan ke transport provider dengan header
auth dari koneksi itu. Paws TIDAK menjadi proxy (lihat §3
butir 5); padanannya adalah env per turn Fase 23 (§7).

### 1.6 Status risiko (dicatat 9Router sendiri)

Registry menandai `claude`, `codex`, `gemini-cli` sebagai
`deprecated: true` + `deprecationNotice: "RISK_NOTICE"`:
client publik CLI itu tidak didokumentasikan sebagai API
publik dan bisa berubah tanpa pemberitahuan (perpindahan
endpoint token Claude `console.anthropic.com` →
`platform.claude.com` → `api.anthropic.com` sudah terjadi).
Paws memakai konstanta yang sama dan harus siap kalau
provider mengubahnya: satu tempat konstanta per provider,
pesan error jujur, dan alur login ulang.

## 2. Yang ditiru dari 9Router (pola, bukan kode)

1. **Satu tempat tambah akun, per provider.** Modal/seksi
   "Sambungkan lewat OAuth" per provider, langkah
   waiting/input/success/error, persis `OAuthModal.js`.
2. **Auth-code + PKCE (S256) untuk Claude dan Codex**,
   auth-code biasa (tanpa PKCE, `access_type=offline`,
   `prompt=consent`) untuk Gemini (nanti). Konstanta
   endpoint/client/scope di §1.1 dipakai verbatim.
3. **Token = satu baris per (user, provider):**
   access + refresh + `expiresAt` + email + data spesifik
   provider (`chatgptAccountId`/`chatgptPlanType`,
   `projectId`). Dedup: login ulang akun yang sama
   MEMPERBARUI baris itu (bukan menambah baris kedua);
   satu akun per (username, provider) tetap berlaku
   (aturan Fase 23).
4. **Refresh malas sebelum pakai**, dengan jendela lead per
   provider, kunci dedup, gabung respons (refresh token
   lama dipertahankan kalau respons tidak membawa yang
   baru), dan error permanen → login ulang.
5. **Nama tampilan dari akun, bukan dari label semata:**
   email dari token/profile (`user:profile` untuk Claude
   via `api/oauth/profile`; `id_token` untuk Codex;
   `userinfo` untuk Gemini) + nama model dari akun.
6. **Fallback manual paste** sebagai warga kelas satu,
   bukan jalan buntu: kalau callback otomatis tidak
   sampai, user paste callback URL lengkap dan server
   yang parse `code`/`state`.

## 3. Yang TIDAK bisa ditiru mentah (beda eksplisit)

1. **Redirect URI loopback tidak bisa dipakai Paws.**
   9Router jalan di mesin user sendiri, jadi callback
   `http://localhost:{port}/callback` (codex: port tetap
   1455) sampai ke servernya. Paws jalan di VPS; browser
   yang login adalah HP Arya, loopback di HP tidak
   mencapai VPS. Padanan: redirect URI publik Paws
   `https://paws.meowlabs.id/api/ai-accounts/oauth/callback/<provider>`
   dicoba sebagai mode 1 (best-effort), TAPI client
   publik CLI (Claude/Codex) hampir pasti menolak
   redirect URI yang tidak terdaftar untuk client itu
   (yang terdaftar: callback console Anthropic +
   loopback). **Mode yang diandalkan adalah mode 2:
   manual paste** (pola remote 9Router): authorize URL
   memakai redirect loopback yang dikenal provider
   (Claude: `https://console.anthropic.com/oauth/code/callback`;
   Codex: `http://localhost:1455/auth/callback`), browser
   mendarat di halaman yang tidak bisa dibuka / halaman
   console, user menyalin URL callback lengkap (yang
   mengandung `?code=...&state=...`) dan menempelnya di
   Paws; server mem-parse, memvalidasi `state`, lalu
   menukar. Mode 1 tetap dibangun (satu callback route
   generik) supaya kalau provider ternyata menerima
   redirect Paws, alur otomatis jalan; kegagalan mode 1
   tidak boleh memblokir mode 2.
2. **`codeVerifier` TIDAK dikembalikan ke browser.**
   9Router mengembalikan verifier ke klien karena
   aplikasinya lokal single-user. Paws menyimpan
   `code_verifier` + `state` server-side (tabel
   `oauth_flows`, sekali pakai, kedaluwarsa 10 menit),
   dan browser hanya memegang `flow_id` acak (bukan
   rahasia kriptografis). Exchange memakai verifier
   dari server, dicocokkan dengan `state` dari callback
   yang ditempel/diterima. Ini lebih aman dari 9Router
   dan wajib, karena Paws multi-user lewat internet.
3. **Device-code untuk Codex: dirancang, ditandai
   community-verified.** 9Router tidak memakai device
   code untuk codex di modal web (pakai loopback 1455),
   tapi CLI Codex mendukungnya (`POST
   https://auth.openai.com/api/accounts/deviceauth/usercode`
   → `user_code` + `verification_uri`;
   `POST .../deviceauth/token` → authorization code +
   parameter PKCE; lalu exchange standar). Sumbernya
   riset komunitas atas `openai/codex` (bukan docs
   resmi OpenAI), jadi alur ini dibangun + diuji lawan
   mock, dan ditandai belum terverifikasi live. Manfaat:
   tanpa redirect URI sama sekali dan tanpa paste —
   user cukup buka URL verifikasi dan ketik kode.
   Urutan di UI Codex: device-code dulu (paling mudah
   dari HP), manual paste sebagai fallback.
   Claude TIDAK punya device-code (auth-code + PKCE
   saja, terverifikasi dari riset komunitas).
4. **Token TIDAK disimpan plaintext.** 9Router menyimpan
   token plaintext di SQLite. Paws memakai enkripsi
   Fase 23 (ChaCha20-Poly1305 via `ring`, kunci
   `PAWS_AI_CREDENTIALS_KEY`, format
   `base64(nonce || ciphertext+tag)`) untuk SETIAP
   token (access, refresh, id_token). Yang plaintext
   hanya field tampilan: email, `expires_at`,
   `provider_data_json` (account id/plan/project id —
   bukan rahasia).
5. **Paws bukan proxy `/v1`.** 9Router meneruskan
   request lewat transport provider. Paws tetap
   menyuntikkan kredensial ke proses CLI agent per
   turn (Fase 23). Maka token OAuth harus diterjemahkan
   ke bentuk yang CLI-nya mau (§7): Claude → env
   `ANTHROPIC_AUTH_TOKEN`; Codex → file
   `$CODEX_HOME/auth.json` per turn (CLI Codex tidak
   punya env var untuk login langganan; lihat §7.2).
6. **Satu akun per (user, provider), bukan pool.**
   9Router membiarkan banyak koneksi per provider
   (pool + prioritas). Paws mempertahankan aturan
   Fase 23: satu akun per provider per user. Login
   ulang = perbarui token baris yang sama.

## 4. Model data + migrasi 026

### 4.1 Tabel baru `oauth_flows` (server-side, sekali pakai)

Migrasi `026_phase24_oauth.sql` (additive-only; JANGAN
mengubah 024/025 yang sudah ter-apply):

```sql
CREATE TABLE oauth_flows (
    id TEXT PRIMARY KEY,              -- flow-<unix>-<rand>
    username TEXT NOT NULL,
    provider TEXT NOT NULL,           -- slug AiProvider
    state TEXT NOT NULL,
    code_verifier TEXT,               -- NULL untuk Gemini (tanpa PKCE)
    redirect_uri TEXT NOT NULL,       -- redirect yang dipakai di authorize URL
    auth_method TEXT NOT NULL,        -- 'pkce_paste' | 'device_code' | 'redirect'
    device_code TEXT,                 -- hanya device-code Codex
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL       -- created_at + 600 (10 menit)
);
CREATE INDEX idx_oauth_flows_user ON oauth_flows(username);
CREATE INDEX idx_oauth_flows_state ON oauth_flows(state);
```

Baris dihapus sesudah dipakai (sukses maupun gagal
exchange) dan sesudah kedaluwarsa (dibersihkan lazily
saat start flow baru + saat exchange). `state` dan
`code_verifier` tidak pernah keluar dari server
(tidak di log, tidak di respons, tidak di snapshot).

### 4.2 Kolom baru `user_ai_accounts` (migrasi 026, additive)

```sql
ALTER TABLE user_ai_accounts ADD COLUMN auth_type TEXT NOT NULL DEFAULT 'api_key';
ALTER TABLE user_ai_accounts ADD COLUMN access_token_enc TEXT;
ALTER TABLE user_ai_accounts ADD COLUMN refresh_token_enc TEXT;
ALTER TABLE user_ai_accounts ADD COLUMN id_token_enc TEXT;
ALTER TABLE user_ai_accounts ADD COLUMN expires_at INTEGER;
ALTER TABLE user_ai_accounts ADD COLUMN email TEXT;
ALTER TABLE user_ai_accounts ADD COLUMN provider_data_json TEXT;
ALTER TABLE user_ai_accounts ADD COLUMN last_refresh_at INTEGER;
```

- Akun API key lama: `auth_type='api_key'`,
  `credential_enc` tetap seperti Fase 23 (tidak
  dimigrasi, tidak disentuh).
- Akun OAuth: `auth_type='oauth'`, `credential_enc`
  NULL (tidak ada API key), tiga token terenkripsi
  masing-masing (reuse `encrypt_api_key` /
  `decrypt_api_key` dari `user_ai.rs` — nama
  fungsinya umum, isinya enkripsi string apa pun),
  `last4` diisi dari 4 karakter terakhir ACCESS
  token (tampilan `....abcd`, konsisten dengan
  akun API key), `base_url`/`model` tetap seperti
  Fase 23 (model dari akun; base URL default
  endpoint resmi provider, tidak diisi gateway
  kecuali user mengisinya).
- `email`: dari profile/id_token/userinfo (§1.2).
  `provider_data_json`: JSON kecil
  (`{"chatgpt_account_id": "...", "chatgpt_plan_type": "..."}` /
  `{"project_id": "..."}`), plaintext, bukan rahasia.
- `SNAPSHOT_VERSION` TIDAK naik: `user_ai_accounts`
  tetap tabel server-side, tidak masuk snapshot
  (alasan sama seperti Fase 23).

### 4.3 Tipe domain (`phase23.rs` + modul baru `phase24.rs`)

- `AuthType`: `ApiKey | OAuth` (parse/serde).
- `UserAiAccount` bertambah: `auth_type: AuthType`,
  `email: Option<String>` (tampilan saja; tidak
  pernah dipakai sebagai kunci).
- `OAuthProvider` = subset `AiProvider` yang punya
  alur OAuth di Fase 24: ClaudeCode, Codex.
  OpenCode TIDAK punya OAuth di Fase 24 (tetap API
  key; alasannya: OpenCode memakai auth CLI-nya
  sendiri per OS user, tidak ada endpoint OAuth
  generik yang bisa Paws pakai — dicatat, bukan
  disembunyikan). Gemini didesain generik di §9,
  belum dibangun.
- Konstanta per provider (satu tempat, `phase24.rs`,
  dikutip dari §1.1): authorize URL, token URL,
  clientId, scope, `codeChallengeMethod`,
  `refreshLeadMs`, encoding refresh, `maxRefreshAgeMs`
  (codex), `trackRefreshAt` (codex), redirect
  loopback per provider (mode paste), callback
  Paws (mode redirect).

## 5. Endpoint (`main.rs`, semua butuh sesi; scope username pemanggil)

Semua route di bawah `/api/ai-accounts/oauth/...`.
Tanpa sesi → 401 seperti endpoint akun lain. Id user
lain → 404 (bukan 403). Token tidak pernah muncul di
respons mana pun.

### 5.1 `POST /api/ai-accounts/oauth/start`

Body `{provider, label?, model?, method?}`.
`method`: `'paste'` (default) | `'redirect'` | `'device'`
(device hanya Codex; provider lain → 400).

- Validasi provider dikenal + punya OAuth (ClaudeCode,
  Codex; OpenCode → 400 "belum mendukung OAuth").
- Buat PKCE (Claude/Codex) + `state` acak + `flow_id`
  acak; simpan baris `oauth_flows` (10 menit).
- `paste`/`redirect`: bangun authorize URL dari
  konstanta §1.1 + `redirect_uri` (paste: loopback
  provider; redirect: callback Paws §5.2) +
  `code_challenge` + `state`. Respons:
  `{ok, flow_id, auth_url, method, redirect_uri}`.
  `codeVerifier` TIDAK dikembalikan.
- `device` (Codex saja): `POST
  https://auth.openai.com/api/accounts/deviceauth/usercode`
  (body sesuai riset komunitas; tanpa client_secret,
  public client) → simpan `device_code` di baris flow.
  Respons: `{ok, flow_id, verification_uri,
  verification_uri_complete?, user_code, interval,
  expires_in}`. User membuka URL + mengetik kode di
  HP-nya sendiri.

### 5.2 `GET /api/ai-accounts/oauth/callback/<provider>`

Mode redirect (best-effort, §3 butir 1). Query
`?code=...&state=...` (atau `error=...`).

- Cari flow by `state` (sekali pakai; tidak ketemu /
  kedaluwarsa → halaman error sederhana "alurnya
  kedaluwarsa, ulangi dari Paws", tanpa detail).
- `error` dari provider → hapus flow, halaman error
  dengan pesan provider apa adanya.
- Sukses: tukar code di server (sama seperti §5.3),
  hapus flow, simpan/perbarui akun (§5.4), lalu
  redirect browser ke `/agents/connections?oauth=ok`
  (atau `?oauth=error&reason=...` yang generik).
  Halaman ini HTML biasa, bukan JSON (browser yang
  membukanya).

### 5.3 `POST /api/ai-accounts/oauth/exchange`

Body `{flow_id, code}` ATAU `{flow_id, callback_url}`.
Dipakai mode paste (dan dipakai internal oleh §5.2).

- Ambil flow by `flow_id` + username pemanggil;
  tidak ada/kedaluwarsa/milik orang lain → 404.
- `callback_url` diparse: ambil `code` + `state`
  dari query; `state` HARUS sama dengan flow
  (kalau tidak → 400, hapus flow). `code` langsung:
  pakai apa adanya (Claude: pisah `code#state`
  seperti 9Router; `state` sesudah `#` harus sama
  dengan flow).
- Tukar code di token endpoint provider (body
  sesuai §1.2: Claude JSON, Codex form). Gagal
  (4xx/5xx provider, JSON tidak dikenal) → 502
  dengan pesan provider yang sudah dipotong
  (tanpa token), hapus flow.
- Sukses → §5.4, hapus flow, respons:
  `{ok, id, email?, provider}` (tanpa token).

### 5.4 Penyimpanan hasil OAuth (dipakai §5.2/§5.3/§5.5)

- `mapTokens`: Claude → access/refresh/expires_in/
  scope; lalu `GET https://api.anthropic.com/api/oauth/profile`
  dengan access token → email (best-effort; gagal
  → email NULL, akun tetap tersimpan).
  Codex → access/refresh/id_token/expires_in;
  ekstrak email + `chatgptAccountId` + `chatgptPlanType`
  dari `id_token` JWT (decode payload base64url,
  TANPA verifikasi signature — hanya baca klaim
  `https://api.openai.com/auth` seperti 9Router
  `extractCodexAccountInfo`; fallback email dari
  access token).
- Upsert akun (satu per (username, provider)):
  kalau sudah ada akun OAuth/API key provider yang
  sama → PERBARUI token + email + `auth_type='oauth'`
  (bukan baris baru; label/model lama dipertahankan
  kecuali body start membawa yang baru).
  `expires_at = now + expires_in`, `status='Connected'`,
  `last_checked=now`, `last_refresh_at=now`.
- Enkripsi tiap token sebelum INSERT/UPDATE
  (kunci kredensial Fase 23; tanpa kunci → 503
  seperti endpoint akun lain).

### 5.5 `POST /api/ai-accounts/oauth/device/poll`

Body `{flow_id}`. Hanya flow `device_code` (Codex).

- Poll provider (`POST .../deviceauth/token` dengan
  `device_code`; respons `authorization_pending` /
  `slow_down` → `{pending: true}`; `expired_token` /
  `access_denied` → hapus flow, 410/400 generik).
- Sukses: respons membawa authorization code +
  parameter PKCE (server-generated, dari riset
  komunitas) → tukar di token endpoint (§5.3) →
  §5.4 → `{ok, id, email?}`.
- UI memanggil tiap `interval` detik sampai sukses
  / `expires_in` habis (maks ~5 menit, ikut
  `expires_in` upstream seperti `OAuthModal.js`).

### 5.6 `POST /api/ai-accounts/oauth/refresh`

Body `{id}` (id akun milik pemanggil).

- Refresh paksa (dipakai tombol "Perbarui token" +
  sebelum Uji). Aturan sama seperti §6; gagal
  permanen → status `Failed` + respons 409
  "login ulang diperlukan"; gagal sementara → 502
  "coba lagi".

### 5.7 `POST /api/ai-accounts/:id/disconnect`

Sama seperti delete Fase 23 tapi bernama "Putuskan"
di UI OAuth (menghapus baris akun + token). Id orang
lain → 404. Endpoint delete lama tetap ada (dipakai
form API key); disconnect memanggil fungsi yang sama.

## 6. Refresh token (meniru §1.4, di server Paws)

- Dipicu lazily: (a) sebelum `account_env` /
  persiapan runtime (§7) kalau `expires_at - now <
  refreshLeadMs` (Claude 4 jam, Codex 10 menit);
  (b) proaktif codex kalau `last_refresh_at` lebih
  tua dari 8 hari; (c) tombol refresh (§5.6);
  (d) sesudah Uji gagal karena token kedaluwarsa
  (satu kali percobaan refresh lalu uji ulang —
  TIDAK lebih, supaya tidak menutupi error lain).
- Kunci dedup: satu refresh per akun dalam satu
  waktu (mutex per `(username, provider)` di
  `AppState`, pola `dedupRefresh` 9Router; dua turn
  bersamaan menunggu hasil yang sama, bukan dua
  refresh — penting untuk Codex karena rotasi
  refresh token sekali pakai).
- Gabung respons seperti 9Router: pertahankan
  refresh token lama kalau respons tidak membawa
  yang baru; `expires_at` baru dari `expires_in`;
  `last_refresh_at = now`; simpan ATOMIK dalam
  satu transaksi (baris akun + token baru) supaya
  dua proses tidak menulis token berbeda.
- Error permanen (`invalid_grant`,
  `refresh_token_expired`, `refresh_token_reused`,
  `refresh_token_invalidated`) → status akun
  `Failed`, respons pemanggil 409 "sambungkan ulang
  akun ...". Error sementara (5xx, timeout, JSON
  rusak) → 503 "coba lagi", status akun tidak
  diubah.
- Refresh TIDAK PERNAH jalan dari browser (token
  refresh tidak pernah keluar dari server).

## 7. Bagaimana token OAuth sampai ke CLI agent

Fase 23 sudah punya `account_env` (env per akun).
OAuth memakai jalur yang sama, dengan satu
percabangan per provider. Prinsip: token OAuth
hanya hidup di memori proses spawn + file
sementara per turn yang dihapus sesudahnya.

### 7.1 Claude: env (sama seperti API key)

- `ANTHROPIC_AUTH_TOKEN` = access token OAuth
  (bukan API key). Claude Code menerima token
  OAuth lewat env ini; CLI-nya sendiri yang
  mengirim header `Authorization: Bearer` +
  `anthropic-beta: oauth-2025-04-20` (9Router
  mengirim beta header itu dari sisi proxy;
  di Paws CLI-lah yang mengirimnya karena
  `claude-agent-acp` menjalankan Claude Code
  asli). Token OAuth TIDAK bisa dipakai untuk
  panggilan API Anthropic langsung di luar
  Claude Code (catatan riset komunitas:
  "This credential is only authorized for use
  with Claude Code") — itu cocok, karena Paws
  memang hanya menjalankan Claude Code lewat
  adapter.
- `ANTHROPIC_BASE_URL` + model seperti Fase 23
  (base URL akun tetap verbatim; kosong =
  `api.anthropic.com`).
- Refresh lazily (§6) sebelum spawn; kalau
  refresh gagal permanen → turn 409 "sambungkan
  ulang akun Claude".

### 7.2 Codex: file `$CODEX_HOME/auth.json` per turn

- CLI Codex TIDAK punya env var untuk login
  langganan (`OPENAI_API_KEY` adalah mode API
  key; riset Crewship: "Codex has no environment
  variable for a subscription login"). Yang
  dibaca CLI adalah `$CODEX_HOME/auth.json`
  (default `~/.codex/auth.json`), skema dari
  `codex-rs/core/src/auth/storage.rs`:
  `{"OPENAI_API_KEY": null, "tokens":
  {"id_token", "access_token", "refresh_token",
  "account_id"}, "last_refresh": ISO}`.
- Padanan Paws (meniru pola Crewship: render
  login per run): sebelum spawn turn/probe,
  server membuat direktori sementara per turn
  (di bawah worktree root turn itu, atau
  `/tmp/paws-codex-<rand>`, mode 0700), menulis
  `auth.json` (mode 0600) dari token akun yang
  sudah di-refresh, lalu spawn `codex-acp`
  dengan env `CODEX_HOME=<dir>` (+ env lain
  kosong — JANGAN set `OPENAI_API_KEY`, karena
  itu meng-override login langganan).
  Sesudah turn selesai (semua jalur keluar,
  termasuk timeout dan error), direktori
  dihapus. Token tidak pernah tertulis di
  worktree git / log.
- `account_env` untuk Codex OAuth mengembalikan
  env KOSONG + penanda runtime "butuh CODEX_HOME"
  (lihat §8: `prepare_oauth_runtime`); runner
  (`agent22.rs`) dan probe (`agent21.rs`) yang
  menyiapkan + membersihkan direktori itu.
  Kalau render gagal → turn gagal tertutup 503,
  tanpa fallback diam-diam ke API key.
- Perhatian: `codex-acp` menjalankan
  `codex app-server`; pewarisan `CODEX_HOME`
  ke proses anak adalah perilaku standar proses
  anak, tapi BELUM terverifikasi live dengan
  adapter sungguhan (sama seperti catatan
  pewarisan env Fase 23 §1.3). Tes mock (§10)
  memakai fake adapter yang membaca
  `$CODEX_HOME/auth.json` dan menegaskan isinya.

### 7.3 OpenCode: tetap API key

Tidak ada alur OAuth di Fase 24 (§4.3). Kartu
OpenCode tetap menampilkan form API key Fase 23.

## 8. Implementasi (modul)

- `crates/paws-core/src/phase24.rs` (baru): konstanta
  per provider (§1.1 + §4.3), `AuthType`,
  `OAuthMethod`, `generate_pkce` (verifier 32 byte
  acak base64url, challenge SHA256 base64url,
  state 32 byte acak — pakai `rand` + `sha2`,
  dep yang sudah ada), `build_auth_url`,
  `parse_callback_url` (ambil code/state dari URL
  tempel; pisah `code#state` Claude), `extract_codex_account`
  (decode JWT payload tanpa verifikasi signature,
  klaim `https://api.openai.com/auth`), validasi
  input flow, `refresh_lead_ms` + `max_refresh_age_ms`
  per provider, error permanen vs sementara
  (`classify_refresh_error`).
- `crates/paws-server/src/oauth.rs` (baru): CRUD
  `oauth_flows` (create/get-by-state/get-by-id/
  delete/expire-sweep), `exchange_code` per
  provider (Claude JSON / Codex form / Gemini form
  + secret — nanti), `map_tokens` + profile,
  `upsert_oauth_account`, `refresh_account`
  (dengan mutex per akun + transaksi atomik),
  `prepare_oauth_runtime` (Claude → env;
  Codex → tulis `auth.json` sementara +
  `CODEX_HOME`; penghapus di semua jalur keluar).
  HTTP client: `reqwest` (sudah ada sebagai dep
  transitif? — periksa `Cargo.toml`; kalau belum
  ada, tambah `reqwest` rustls, BUKAN `curl`
  subprocess; timeout 30 dtk per request token,
  10 dtk untuk profile).
- `crates/paws-server/src/user_ai.rs`: tambah
  `get_oauth_tokens` (dekripsi 3 token),
  `update_oauth_tokens` (transaksi atomik),
  `create_or_update_oauth_account`; `account_env`
  bercabang: API key → seperti Fase 23; OAuth →
  refresh lazily (§6) lalu env §7.1 / penanda
  §7.2.
- `crates/paws-server/src/main.rs`: route §5
  + `AppState.oauth_refresh_locks`
  (`Mutex<HashMap<(String, String), Arc<Mutex<()>>>>`
  atau setara); `test_ai_account` + `run_thread_turn`
  memakai `prepare_oauth_runtime` (Codex) dan
  membersihkannya; `test_connection_handler`
  tidak berubah bentuknya (env datang dari
  `account_env_for_user` yang sudah bercabang).
- `crates/paws-sqlite/migrations/026_phase24_oauth.sql`
  (§4.1/§4.2) + guard tes migrasi (seperti
  guard 025: SQL tabel mengandung kolom baru).
  Catatan build: `sqlx::migrate!` tidak rebuild
  saat file migrasi baru ditambah — `cargo clean -p
  paws-sqlite` dulu (pelajaran 23 Nov 2026 +
  PR #24).
- `crates/paws-app/src/sync.rs`: `post_oauth_start`,
  `post_oauth_exchange`, `post_oauth_device_poll`,
  `post_oauth_refresh`, `post_oauth_disconnect`.
- `crates/paws-app/src/pages/connections.rs`:
  `AiAccountsSection` bertambah tombol
  "Sambungkan lewat OAuth" per provider yang
  mendukung (Claude, Codex) + status metode
  (`API key` / `OAuth` + email kalau ada) +
  tombol "Putuskan" (disconnect) + "Perbarui
  token" (refresh). Modal/panel alur OAuth
  (langkah waiting/input/success/error meniru
  `OAuthModal.js`): untuk `paste` — tampilkan
  auth URL + tombol Copy + input tempel callback
  URL + tombol "Sambungkan"; untuk `device`
  (Codex) — tampilkan `verification_uri` +
  `user_code` besar + status polling; sukses →
  reload daftar akun. Teks lama "login langganan
  ... tetap login di VPS sampai ada alur OAuth"
  DIHAPUS (alur itu yang dibangun di sini) dan
  diganti "Sambungkan akun langgananmu (Claude
  Pro/Max, ChatGPT) lewat OAuth, atau pakai API
  key seperti biasa."
- `UserAiAccount` (core) bertambah `auth_type`
  + `email` (§4.3); UI menampilkannya, TIDAK
  pernah menampilkan token.

## 9. Gemini + provider lain (desain generik, BELUM dibangun)

- Pola yang sama (§5–§8) berlaku generik:
  konstanta di `phase24.rs` + satu cabang
  `exchangeToken`/`mapTokens` per provider.
- Gemini: auth-code tanpa PKCE + client_secret;
  client publik Gemini CLI (§1.1) bisa dipakai
  seperti 9Router, ATAU Arya mendaftarkan OAuth
  client web-nya sendiri di Google Cloud Console
  (tipe Web application, redirect URI persis
  callback Paws §5.2, scope §1.1) lalu client
  ID/secret-nya disimpan sebagai env server
  (`PAWS_GOOGLE_OAUTH_CLIENT_ID` /
  `PAWS_GOOGLE_OAUTH_CLIENT_SECRET`, tidak
  pernah di chat/repo). Konsumsi token Gemini
  oleh CLI: `gemini-cli` membaca file kredensial
  OAuth di home-nya (bukan env) — padanannya
  perlu dirancang seperti §7.2 saat gilirannya
  (direktori sementara + file kredensial),
  belum diputuskan di Fase 24.
- Provider lain (Antigravity, Cursor, Kiro, dsb.)
  mengikuti pola yang sama kalau alur OAuth-nya
  terverifikasi dari sumber; JANGAN menebak
  endpoint/client.

## 10. Tes (mock, tanpa provider sungguhan)

- Mock OAuth provider lokal (HTTP server di tes,
  pola `mock-a2a-server.py` / fake adapter Fase
  23): endpoint authorize (mengembalikan code
  palsu), token (tukar code → token palsu;
  refresh → token baru), profile (Claude),
  device-code Codex (usercode → token).
  Base URL mock disuntikkan lewat konstanta
  provider yang bisa di-override di tes
  (jangan hardcode URL provider di fungsi
  exchange; terima `OAuthConfig` sebagai
  parameter).
- Unit (core): PKCE (verifier 43–128 karakter,
  challenge = SHA256 base64url), parse callback
  URL (code+state, `code#state`, URL tanpa
  code → error), ekstrak klaim Codex dari JWT
  palsu, klasifikasi error refresh.
- Integrasi (server): start → exchange lengkap
  lawan mock (akun tersimpan, token terenkripsi
  di DB, `last4` saja yang tampil di list);
  state reuse ditolak (flow sekali pakai);
  `state` salah ditolak; code salah ditolak
  (mock 400 → 502); token TIDAK PERNAH muncul
  di respons list/get, di snapshot, atau di log
  (tes grep DB file + respons); refresh jalan
  (mock kembalikan access baru; refresh token
  lama dipertahankan kalau respons tidak membawa
  yang baru); refresh permanen → status Failed
  + 409; device-code Codex lengkap lawan mock;
  disconnect menghapus baris + token tidak
  bisa lagi dipakai (`account_env` → None).
- `cargo check --workspace --all-targets` +
  wasm check 0 warning; `cargo test --workspace`
  hijau (catat jumlah); `verify/paws-p24-verify.py`
  (baru, pola p23: fake adapter + mock OAuth,
  alur UI lengkap: klik OAuth → tempel callback
  → akun "Tersambung · email" → Uji → Putuskan;
  0 page/console error) + regresi p21 (58/58)
  + p22 (27/27) + p23 (40/40), tanpa mengubah
  cek verify lama.

## 11. Yang harus Arya lakukan sendiri

1. **Claude dan Codex: TIDAK ADA yang perlu
   didaftarkan.** Alur memakai client publik
   CLI resmi (Claude Code / Codex CLI), sama
   seperti 9Router. Tidak ada client secret,
   tidak ada dashboard yang diisi. Risiko
   yang dicatat jujur (§1.6): ini jalur
   tidak didokumentasikan sebagai API publik
   dan bisa berubah tanpa pemberitahuan;
   kalau suatu hari provider menolaknya,
   Paws menampilkan pesan itu apa adanya dan
   alur API key tetap jalan.
2. **Login OAuth-nya sendiri, dari HP.** Sesudah
   deploy, buka Sambungan Agent → "Sambungkan
   lewat OAuth" → buka URL authorize di browser
   → login akun Claude Pro/Max atau ChatGPT-nya
   → tempel callback URL (Claude) atau ketik
   kode device (Codex). Mus tidak bisa login
   atas nama Arya, dan tidak boleh meminta
   password/token-nya lewat chat.
3. **Gemini (nanti):** kalau mau alur OAuth
   Gemini langsung ke Paws (bukan client
   publik CLI), daftarkan OAuth client Web di
   Google Cloud Console dengan redirect URI
   persis `https://paws.meowlabs.id/api/ai-accounts/oauth/callback/gemini-cli`
   dan scope §1.1; kirim client ID/secret lewat
   jalur aman (mus yang menuliskan ke env
   server), JANGAN lewat chat.
4. **Adapter di VPS** (kerjaan paralel yang sudah
   jalan): `claude-agent-acp` + `codex-acp`
   harus terpasang supaya turn OAuth ada yang
   menjalankannya. Tanpa adapter, akun OAuth
   bisa tersambung + teruji handshake-nya, tapi
   turn tidak jalan.

## 12. Yang TIDAK dibangun / belum terverifikasi

- OAuth sungguhan lawan provider asli (butuh
  akun + login Arya; semua bukti memakai mock).
- Device-code Codex lawan endpoint asli (riset
  komunitas; mock membuktikan bentuknya, bukan
  persetujuan OpenAI).
- Mode redirect langsung ke Paws (§5.2) lawan
  provider asli (kemungkinan besar ditolak
  karena redirect URI tidak terdaftar — mode
  paste yang diandalkan).
- Pewarisan `CODEX_HOME` lewat `codex-acp` ke
  `codex app-server` (perilaku standar proses
  anak, belum terverifikasi live).
- Token OAuth Claude di luar Claude Code
  (sengaja tidak didukung: token itu hanya
  berlaku untuk Claude Code).
- Gemini + provider lain (§9); rotasi
  `PAWS_AI_CREDENTIALS_KEY` (tetap belum ada —
  rotasi = semua akun sambung ulang, seperti
  Fase 23); isolasi proses agent per user
  (temuan Fase 23 §2.3, tetap berlaku:
  proses agent jalan sebagai OS user server
  dan bisa membaca file DB + file kunci —
  direktori `CODEX_HOME` sementara per turn
  juga dibaca proses itu selama turn jalan;
  enkripsi melindungi dari pencurian file,
  bukan dari proses agent).

## 13. Rencana build

1. Core `phase24.rs` (konstanta, PKCE, parse,
   ekstrak klaim, klasifikasi error) + tes.
2. Migrasi 026 + persistensi (`user_ai.rs`
   cabang OAuth + `oauth.rs` CRUD flow).
3. `oauth.rs` exchange/refresh/runtime
   (Claude env, Codex CODEX_HOME).
4. Endpoint §5 + `account_env` bercabang +
   runner/probe memakai runtime.
5. UI OAuth (tombol + panel alur + status).
6. Mock OAuth + tes integrasi + verify
   `paws-p24-verify.py` + regresi p21/p22/p23.
7. Audit `PHASE24-OAUTH-AUDIT.md` + entri GOAL.md
   + PR dari main `db13470` (tanpa merge/deploy).
