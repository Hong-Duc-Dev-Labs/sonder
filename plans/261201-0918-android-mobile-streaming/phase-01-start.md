---
phase: 1
title: "Phase 1: Sonder Server Crate & Lossless Streaming API"
status: todo
priority: P1
effort: "1.5d"
dependencies: []
---

# Phase 1: Sonder Server Crate & Lossless Streaming API

## Goal

Create `crates/sonder-server`, an embeddable self-signed TLS HTTPS streaming server backed by a read-only `sonder-library` connection, `sonder-decode`, and `sonder-lyrics` that serves authenticated local library metadata, validated artwork, synced lyrics, and byte-exact HTTP Range lossless audio streams over LAN with mDNS advertisement.

## Files to Create / Modify

- Modify: `Cargo.toml` (add `sonder-server` workspace dependency + shared deps: `axum`, `axum-server` with `tls-rustls`, `rcgen`, `tokio`, `tokio-util`, `tower`, `tower-http`, `mdns-sd`, `getrandom`)
- Modify: `crates/sonder-library/src/lib.rs` & `crates/sonder-library/src/schema.rs` *(Red Team #4)*: add `Library::open_read_only(db_path, art_dir)` using `OpenFlags::SQLITE_OPEN_READ_ONLY | SQLITE_OPEN_NO_MUTEX` (never runs migrations or WAL mutation)
- Modify: `crates/sonder-library/src/art.rs` *(Red Team #3)*: add `ArtCache::validated_thumbnail_path(&self, hash: &str, size: u32) -> Option<PathBuf>` enforcing 16..=128 ASCII lowercase hex + `THUMB_SIZES` (`[300, 1000]`) allowlist so both Desktop and `sonder-server` share one traversal-safe path resolver
- Create: `crates/sonder-server/Cargo.toml`
- Create: `crates/sonder-server/src/lib.rs` (`ServerConfig` with `db_path`, `art_dir`, `tokens_path`, `cert_dir`, `lyrics_cache_dir`, `lyrics_online: Arc<AtomicBool>`, `port`, `server_name`; `ServerHandle` owning a dedicated Tokio runtime on a named background thread with bounded shutdown + `CancellationToken`) *(Red Team #4, #8)*
- Create: `crates/sonder-server/src/tls.rs` *(Red Team #2)*: generate & persist self-signed ECDSA P-256 certificate (`rcgen`) in `cert_dir`, compute SHA-256 SPKI fingerprint for QR pinning
- Create: `crates/sonder-server/src/auth.rs` *(Red Team #2, #9, #10)*: 256-bit `getrandom` one-time pairing secret (URL-safe base64, 5-minute TTL, per-IP rate limiting + immediate invalidation after 5 failed attempts), `POST /api/v1/pair` (4 KiB body limit, `deviceName` <= 64 chars, max 20 paired devices), persist only `SHA-256(token)` digests in `mobile_tokens.json`, constant-time verification, header-only `Authorization: Bearer <token>` (forbid query-string tokens)
- Create: `crates/sonder-server/src/routes/library.rs` *(Red Team #1, #4, #10)*: paginated read endpoints (`limit`/`offset` on `/tracks` and `/albums`) filtering strictly to `TrackSource::Local` (excluding `TrackSource::Gdrive` in v1), executed inside `tokio::task::spawn_blocking`
- Create: `crates/sonder-server/src/routes/media.rs` *(Red Team #1, #3, #4, #7)*:
  - `GET /api/v1/art/{hash}?size=thumb|full` mapped to `300`/`1000` via `ArtCache::validated_thumbnail_path`
  - `GET /api/v1/lyrics/{track_id}` mirroring Desktop's `load_lyrics_for` inside `spawn_blocking` (local sidecar/embedded + `sonder_lyrics::Cache`, gating `sonder_lyrics::Online` strictly behind `lyrics_online` flag, rejecting `TrackSource::Gdrive`)
  - `GET /api/v1/stream/{track_id}` with `ConcurrencyLimitLayer`, strict `TrackSource::Local` check, RFC 9110 `Range` / `206 Partial Content`, `(mtime, size)` `ETag` + `If-Range` validation (returning `200 OK` if re-tagged mid-stream), native byte-exact Range for FLAC/WAV, lossless on-the-fly WAV/PCM stream via `sonder-decode` for ALAC/AIFF (or `415` if seekable Range requested without transcode), and structured `415 {"code":"dsd_not_supported_v1"}` for DSD
- Create: `crates/sonder-server/src/discovery.rs` (mDNS `_sonder._tcp.local.` advertisement with server name, port, protocol version, and TLS fingerprint prefix; explicit `unregister()` on shutdown)
- Create: `crates/sonder-server/tests/api_integration.rs`

## Implementation Steps

1. **Extend `sonder-library` Safely:**
   - Add `Library::open_read_only` (`SQLITE_OPEN_READ_ONLY | SQLITE_OPEN_NO_MUTEX`) and `ArtCache::validated_thumbnail_path` (shared with `app/src-tauri/src/art.rs`).
2. **Scaffold `crates/sonder-server` & Dedicated Runtime (`lib.rs`, `tls.rs`):**
   - `ServerHandle::start(config)` spawns a named background thread owning a `tokio::runtime::Runtime` so callers (including `AppState::open` on a non-Tokio thread) never panic.
   - `ServerHandle::stop(timeout)` triggers a `CancellationToken`, unregisters mDNS immediately, and drains open streams within `timeout` (default 1s) before dropping the runtime.
   - Generate and persist a self-signed TLS cert (`rcgen`) + compute its SHA-256 SPKI fingerprint exposed via `ServerHandle::cert_fingerprint()`.
3. **Design Versioned JSON DTOs (`/api/v1/...`):**
   - Track metadata: `id`, `title`, `artist`, `album`, `albumId`, `trackNo`, `discNo`, `durationMs`, `format`, `sampleRate`, `bitDepth`, `channels`, `isDsd`, `artHash`, `artColors: Vec<String>` (`#rrggbb` directly from `sonder-library`), `isFavorite` (read-only in v1).
   - Paginated responses (`{ items, total, limit, offset }`) for `/api/v1/tracks` and `/api/v1/albums`; exclude `TrackSource::Gdrive` rows in v1 so cloud files never break streams or leak over LAN.
   - `GET /api/v1/health`: `{ serverName, version, apiVersion: 1, dsdSupported: false }`.
4. **Implement Pairing & Hashed Token Auth (`auth.rs`):**
   - Generate 256-bit `getrandom` one-time pairing secret encoded in `sonder://pair?host=<ip>&port=<port>&code=<secret>&fp=<sha256>&name=<host>`.
   - Enforce `DefaultBodyLimit::max(4096)`, `deviceName` <= 64 chars, max 20 paired devices, per-IP rate limiting, and immediate code invalidation after 5 failed attempts on `POST /api/v1/pair`.
   - Persist only `SHA-256(token)` digests in `mobile_tokens.json` (never raw tokens); validate `Authorization: Bearer <token>` via constant-time digest comparison; reject query-string tokens.
5. **Implement Media Routes (`routes/media.rs`):**
   - Run all SQLite queries, `sonder_library::read_file`, and `sonder_lyrics` lookups inside `tokio::task::spawn_blocking`.
   - Enforce `ArtCache::validated_thumbnail_path` for `/api/v1/art/{hash}?size=thumb|full` (`thumb -> 300`, `full -> 1000`).
   - On `/api/v1/stream/{track_id}`, reject `TrackSource::Gdrive` (`501 {"code":"remote_source_not_supported_v1"}`) and DSD (`415 {"code":"dsd_not_supported_v1"}`); for FLAC/WAV serve byte-exact `206 Partial Content` with `ETag` (`mtime-size`) and `If-Range` validation; for ALAC/AIFF stream lossless WAV/PCM decoded via `sonder-decode` (ensuring bit-exact PCM playback on Media3).
6. **Write Integration Tests (`tests/api_integration.rs`):**
   - Verify unauthenticated requests return `401`; 5 bad pairing attempts invalidate the code; revoked token fails immediately; `mobile_tokens.json` contains no raw token.
   - Verify `GET /api/v1/art/..%2F..%2Fsecret` returns `400`/`404` (path traversal blocked).
   - Verify `Range: bytes=0-1023` returns `206` with exact bytes and mismatched `If-Range` returns `200 OK`.
   - Verify `TrackSource::Gdrive` rows are excluded from library listings and rejected on `/stream` and `/lyrics`; DSD returns `415`.

## Todo

- [ ] Add `Library::open_read_only` and `ArtCache::validated_thumbnail_path` in `sonder-library`
- [ ] Add `crates/sonder-server` to Cargo workspace with `axum`, `rustls`/`rcgen`, `tokio`, `mdns-sd`
- [ ] Implement `tls.rs` self-signed cert persistence and SHA-256 SPKI fingerprint
- [ ] Implement `auth.rs` 256-bit pairing secret, lockout/rate-limit, body/device caps, and SHA-256 token store
- [ ] Implement `routes/library.rs` paginated `TrackSource::Local`-only endpoints via `spawn_blocking`
- [ ] Implement `routes/media.rs` validated art, `lyrics_online`-gated lyrics, `If-Range` FLAC/WAV streaming, and `sonder-decode` lossless PCM stream for ALAC/AIFF
- [ ] Implement `discovery.rs` mDNS registration with clean `unregister()` and bounded `ServerHandle::stop()`
- [ ] Add `tests/api_integration.rs` and verify `cargo test --workspace` & `cargo clippy`

## Success Criteria

- `cargo test -p sonder-server` and `cargo test -p sonder-library` pass all auth, lockout, path-traversal, GDrive-exclusion, Range/`If-Range`, and ALAC/AIFF stream tests.
- `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all -- --check` pass.
- Existing `sonder-engine`, `sonder-output`, and `sonder-verify` bit-perfect tests remain green.
