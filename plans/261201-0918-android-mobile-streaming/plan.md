---
title: "Sonder Android Companion & Lossless LAN Streaming (v1)"
description: "Build an embedded TLS-authenticated lossless streaming server in Sonder Desktop (crates/sonder-server) and a native Android app (Kotlin + Jetpack Compose + Media3) in monorepo android/ matching DESIGN.md."
status: pending
priority: P1
effort: "~6 days"
branch: main
tags: [feature, backend, mobile, android, api, ui]
blockedBy: []
blocks: []
created: 2026-12-01
---

# Sonder Android Companion & Lossless LAN Streaming (v1)

## Overview

Enable Android devices to browse the Sonder Desktop local music library and stream bit-exact lossless audio over LAN (or Tailscale) using self-signed TLS with QR-pinned fingerprints, paired with a native Kotlin + Jetpack Compose UI that faithfully reproduces Sonder Desktop's *Atmospheric Cosmic Glass* design system ([DESIGN.md](../../DESIGN.md)).

## Goals

| # | Goal | Priority |
|---|------|----------|
| 1 | Embed a TLS-authenticated HTTP Range lossless streaming & read-only library API (`crates/sonder-server`) in Sonder Desktop with 256-bit QR pairing and mDNS discovery | P1 |
| 2 | Expose Mobile Streaming toggle, QR pairing, and device token management in Sonder Desktop Settings (`en`/`vi`) without touching the desktop bit-perfect audio path | P1 |
| 3 | Ship a native Android app (`android/`, Kotlin + Jetpack Compose + Media3) with background playback, lock-screen controls, USB DAC bit-perfect support (Android 14+), and desktop-parity UI | P1 |

## Architecture & Extension Trace

- **Monorepo Layout:** `crates/sonder-server` (Rust HTTPS server) + `android/` (Gradle/Kotlin/Compose). Keeps `DESIGN.md`, API contracts, and future `UniFFI` Rust bindings in one repository while leaving `app/` (desktop Tauri bundle) strictly desktop-first per `AGENTS.md`.
- **v1 Audio Boundary:** Android defines a clean `PlaybackBackend` interface implemented in v1 by **Media3 ExoPlayer** (`MediaSessionService`) for native FLAC/WAV HTTP Range streaming (plus server-side `sonder-decode` lossless WAV/PCM streaming for ALAC/AIFF) and Android 14+ USB DAC bit-perfect mixer attributes.
- **Extension Trace (Next Variant — Local Lossless + Rust `UniFFI` for DSD/PEQ):** When v2 adds on-device local files, DSD decoding (`sonder-decode`), and PEQ/AutoEQ (`sonder-dsp`), the `LibraryRepository` and `PlaybackBackend` interfaces stay stable; only a second `LocalLibrarySource` and `RustOboePlaybackBackend` (compiled via `cargo-ndk` + `UniFFI`) are added behind them — zero UI rewrites, zero speculative plugin scaffolding in v1.

## Constraints & Non-Goals

- **Constraints:** Preserve desktop Exclusive bit-perfect output (`sonder-verify` must pass); never serve cleartext HTTP or unauthenticated library/audio endpoints; store only SHA-256 token digests on Desktop; keep `sonder-server` strictly read-only on SQLite; no mobile nav/frameworks inside `app/`; CI/CD (if added later) stays build/release-only.
- **Non-Goals (v1):** Google Drive (`TrackSource::Gdrive`) re-streaming over LAN, on-device local file scanning, native DSD decoding on Android, PEQ/AutoEQ on Android, favorite mutations from mobile, Desktop Remote Control, iOS app, and offline file sync (all deferred to v2).

## Phases

| # | Phase | Status |
|---|-------|--------|
| 1 | [Phase 1: Sonder Server Crate & Lossless Streaming API](./phase-01-start.md) | Pending |
| 2 | [Phase 2: Desktop Integration & Pairing Settings UI](./phase-02-desktop-integration-and-pairing-ui.md) | Pending |
| 3 | [Phase 3: Android Foundation, Pairing & Lossless Media3 Streaming](./phase-03-android-foundation-and-lossless-streaming.md) | Pending |
| 4 | [Phase 4: Desktop-Parity Visual Polish & Full Verification](./phase-04-android-desktop-parity-ui-and-verification.md) | Pending |

## Success Criteria

- [ ] `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings` pass (including `sonder-server` TLS/auth, Range + `If-Range`, path-traversal, and `sonder-verify` bit-perfect tests).
- [ ] `pnpm --dir app check`, `pnpm --dir app test`, and `pnpm --dir app build` exit 0.
- [ ] `./gradlew :app:testDebugUnitTest :app:lintDebug :app:assembleDebug` in `android/` exits 0 using local Temurin JDK 17 + Android SDK.
- [ ] End-to-end LAN flow verified: scan QR on Android (pinned TLS) → browse local albums/artists/tracks/playlists/favorites → stream lossless FLAC/WAV (and ALAC/AIFF via lossless PCM stream) with background playback, seek, synced lyrics, `AmbientBackdrop`, `VinylDisc` + `Tonearm`, and `SignalPath`.

## Red Team Review

### Session — 2026-12-01
**Findings:** 11 (11 accepted, 0 rejected)
**Severity breakdown:** 7 Critical, 3 High, 1 Medium

| # | Finding | Severity | Disposition | Applied To |
|---|---------|----------|-------------|------------|
| 1 | `TrackSource::Gdrive` virtual paths crash `/stream` & `/lyrics` and leak cloud metadata | Critical | Accept | Phase 1 |
| 2 | Cleartext HTTP + brute-forceable 6-digit pairing code + Android CIDR cleartext impossibility | Critical | Accept | Phase 1, Phase 2, Phase 3 |
| 3 | Path traversal on `/api/v1/art/{hash}` + `ArtCache` `[300, 1000]` size mismatch | Critical | Accept | Phase 1 |
| 4 | Blocking `!Sync` `Library` & `ureq` lyrics on Tokio workers + missing `open_read_only` & `lyrics_online` gate | Critical | Accept | Phase 1, Phase 2 |
| 5 | `settings_set` silently clobbers `MobileServerSetting` from stale frontend state | Critical | Accept | Phase 2 |
| 6 | `@fontsource` `.woff2`-only assets break Android `aapt2` & `Momo Trust Sans` lacks `tnum` | Critical | Accept | Phase 3 |
| 7 | Media3 lacks AIFF/ALAC decoders + missing `If-Range` ETag check on re-tagged files | Critical | Accept | Phase 1, Phase 3 |
| 8 | Tokio runtime panic in `AppState::open` + synchronous `RunEvent::Exit` shutdown hang & orphan mDNS | High | Accept | Phase 1, Phase 2 |
| 9 | Plaintext `mobile_tokens.json` (no Windows ACL) + deprecated `EncryptedSharedPreferences` | High | Accept | Phase 1, Phase 3 |
| 10 | `artColors` `#rrggbb` mismatch, unpaginated `/tracks`, DoS bounds, `SONDER_UPDATE_BINDINGS=1`, `server_name` typo | High | Accept | Phase 1, Phase 2 |
| 11 | Phase 4 favorite toggle lacks write API & closing Desktop (`mini.rs`) kills active mobile streams | Medium | Accept | Phase 2, Phase 4 |

### Whole-Plan Consistency Sweep
- Frontmatter & phase links verified across `plan.md` and `phase-01`..`phase-04` (`ak plan validate`: valid).
- All cross-phase contracts aligned: `artColors: Vec<String>` (`#rrggbb`), `ArtCache` `300`/`1000` with hex validation, `TrackSource::Local`-only in v1, self-signed TLS + SHA-256 SPKI fingerprint in QR, read-only SQLite + favorite status read-only in v1, and `SONDER_UPDATE_BINDINGS=1`.

<!-- slug: android-mobile-streaming -->
