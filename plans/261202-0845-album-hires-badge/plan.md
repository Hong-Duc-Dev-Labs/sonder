---
title: "Album Card Hi-Res Audio Badge"
description: "Expose album-level Hi-Res status from sonder-library through Tauri/sonder-server DTOs and render a Hi-Res Audio badge on Sonder Desktop album cards."
status: pending
priority: P2
effort: "~1 day"
branch: hongducdev/zander
tags: [feature, library, dto, sonder-server, ui, desktop]
blockedBy: []
blocks: []
created: 2026-12-02
---

# Album Card Hi-Res Audio Badge

## Overview

Surface a **Hi-Res Audio** indicator directly on album cards across Sonder Desktop (`HomeView`, `Albums` grid, and `ArtistView`) while keeping the `sonder-server` LAN API forward-compatible for Sonder Mobile.

## Goals

| # | Goal | Priority |
|---|------|----------|
| 1 | Compute `is_hi_res: bool` on `AlbumSummary` in `sonder-library` without breaking `ALBUM_SELECT` callers or inflating aggregates | P1 |
| 2 | Expose `isHiRes` on Tauri `Album` (`bindings.ts`) and `sonder-server` `AlbumDto` (respecting `TrackSource::Local` filtering) | P1 |
| 3 | Render an accessible, truncation-safe Hi-Res Audio badge in `AlbumCard.svelte` aligned with `DESIGN.md` and virtualized `AlbumGrid` geometry | P1 |

## Owner Decision Points (Lock Before Implementation)

Two product/design choices are parameterized in the phases and must be confirmed by the owner before coding:

1. **Hi-Res Threshold Rule:**
   - **Option A — Existing Sonder `isHiRes` (`app/src/lib/format.ts:80`, `TrackList.svelte:129`):**
     `(bits > 16 || rate > 48_000 || codec IN ('dsf', 'dff'))`.
     Matches `AlbumView` and `TrackList` accent badges (includes 24-bit/44.1–48 kHz studio masters).
   - **Option B — Strict JAS-aligned Hi-Res (+ optional `fakeHiRes` suppression):**
     `((bits >= 24 AND rate >= 88_200) OR codec IN ('dsf', 'dff'))` (or `rate >= 96_000`), optionally excluding tracks whose fresh `quality_checks` row (`q.mtime = t.mtime AND q.size = t.size`) has `verdict = 'fakeHiRes'`.
     Prevents 24/44.1 or upsampled `fakeHiRes` albums from wearing a JAS-style Hi-Res badge, but diverges from `AlbumView`/`TrackList` unless `format.ts:80` is updated together.
2. **Badge Visual Style & Placement:**
   - **Style 1 (Classic Gold/Black JAS-style):** `#f2c94c` (`--warn` / gold) on `#000000` with `1px` gold border; high audiophile recognition, slightly outside Cosmic Glass neutral chrome.
   - **Style 2 (Atmospheric Cosmic Glass):** Uses `DESIGN.md` tokens (`--soft-hover`, `--hairline`, `--ink`, `--r-pill` or subtle `4px` tag), matching `.badge.accent` (`app/src/app.css:516-519`).
   - **Placement 1 (Inline beside title/artist block below cover):** Preserves `AlbumGrid.svelte:16` `TEXT_HEIGHT = 56`, never obscures cover art or the sliding vinyl hover animation, and keeps long titles truncated cleanly with `min-width: 0`.
   - **Placement 2 (Cover overlay pill):** Leaves full width for long titles, but covers artwork and requires a dark glass scrim (`rgb(16 16 19 / 0.8)`) over bright covers.

## Architecture & Extension Trace

- **Single Source of Truth in SQL:** `ALBUM_SELECT` (`crates/sonder-library/src/query.rs:133-138`) is shared by `albums_page`, `album`, `artist` (`albums` + `appears_on`), and `recent_albums` (`crates/sonder-library/src/history.rs:300-318`). Adding one aggregated boolean expression there populates every album list and detail view in one place.
- **Transport Boundary:** `AlbumSummary.is_hi_res` maps 1:1 to `dto::Album.is_hi_res` (`isHiRes` in `bindings.ts`) for Desktop, and to `AlbumDto.is_hi_res` (`isHiRes`) in `crates/sonder-server/src/routes/library.rs` for LAN clients. `sonder-server` recomputes `is_hi_res` over `TrackSource::Local` tracks only so hidden Google Drive tracks never leak into mobile badges.
- **Extension Trace (Next Variant — Sonder Mobile Android):** When Sonder Mobile (`android/`) consumes `AlbumDto.isHiRes` from `/api/v1/library/home`, `/albums`, and `/artists/{id}`, the JSON contract is already present and backward-compatible (additive boolean field, ignored by older clients); only Android's `AlbumDto` data class and Compose `AlbumCard` composable need to read `isHiRes` with zero backend changes.

## Constraints & Non-Goals

- **Constraints:** Preserve bit-perfect audio path; adhere to `DESIGN.md` contrast ($\ge 5.3:1$ on glass, $\ge 10.6:1$ on canvas) and `reducedMotion()`; keep `AlbumGrid.svelte` virtualized `rowHeight` exact; keep `bindings.ts` in sync via `SONDER_UPDATE_BINDINGS=1`.
- **Non-Goals:** No new SQLite schema migration or `albums` table column (computed at query time via existing `tracks_album` index and `quality_checks` PK); no separate Hi-Res filter/sort mode in `AlbumGrid`; no changes to Sonder Mobile (`android/`) in this plan.

## Phases

| # | Phase | Status |
|---|-------|--------|
| 1 | [Phase 1: Library Query, Tauri DTO & sonder-server Contract](./phase-01-backend-and-server-dto.md) | Pending |
| 2 | [Phase 2: Desktop AlbumCard UI, i18n & Layout Verification](./phase-02-desktop-album-card-ui.md) | Pending |

## Success Criteria

- [ ] `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings` pass (including `sonder-library` mixed-format/DSD/`fakeHiRes` tests, `app/src-tauri` `typescript_bindings_are_up_to_date`, and `sonder-server` integration tests).
- [ ] `pnpm --dir app check` and `pnpm --dir app test` exit 0.
- [ ] Visual check across `HomeView`, `AlbumGrid`, and `ArtistView` at `1280px`, `900px`, and `640px` confirms zero horizontal overflow, zero virtual-grid row clipping, and clean title/artist ellipsis truncation.

## Red Team Review

### Session — 2026-12-02
**Findings:** 7 (7 accepted, 0 rejected)
**Severity breakdown:** 3 Critical, 3 High, 1 Medium

| # | Finding | Severity | Disposition | Applied To |
|---|---------|----------|-------------|------------|
| 1 | `AlbumGrid.svelte:16,32` hardcodes `TEXT_HEIGHT = 56` for virtualized `rowHeight`; a third line or wrapped badge below `.artist` clips/overlaps the next row | Critical | Accept | Phase 2 |
| 2 | `sonder-server/src/routes/library.rs:536-560` & `330-342` filters out `TrackSource::Gdrive`; `AlbumDto::from` would leak Gdrive Hi-Res status onto local-only albums | Critical | Accept | Phase 1 |
| 3 | `ALBUM_SELECT` (`query.rs:133-138`) + `quality_checks` (`0005_quality.sql:6`) needs `COALESCE(t.bits, 0)` for `NULL` bit depths and PK-safe `LEFT JOIN` (`q.mtime = t.mtime AND q.size = t.size`) to avoid row multiplication or stale `fakeHiRes` suppression | Critical | Accept | Phase 1 |
| 4 | `AlbumCard.svelte:75-88` uses `.open::after { inset: 0; z-index: 1; }`; a sibling badge without `z-index: 2` loses hover tooltips, while placing it inside `.open` appends to the button's accessible name unless `aria-hidden` / `title` is scoped cleanly | High | Accept | Phase 2 |
| 5 | `app/src-tauri/src/main.rs:296-311` fails `typescript_bindings_are_up_to_date` if `dto::Album` is updated without regenerating `app/src/lib/bindings.ts` via `SONDER_UPDATE_BINDINGS=1` | High | Accept | Phase 1 |
| 6 | Option B (`fakeHiRes` suppression / $\ge 24\text{-bit}/88.2\text{ kHz}$) diverges from `AlbumView.svelte:20` & `TrackList.svelte:129` (`format.ts:80`), causing card vs detail badge contradictions unless unified | High | Accept | Phase 1, Phase 2 |
| 7 | `AlbumCard.svelte:97-110` at `MIN_CARD = 176` (`AlbumGrid.svelte:13`, `ArtistView.svelte:155`) risks squeezing `.title`/`.artist` if an inline badge is too wide or lacks `flex-shrink: 0` + `min-width: 0` | Medium | Accept | Phase 2 |

### Whole-Plan Consistency Sweep
- Frontmatter, phase links, and `file:line` references verified against `crates/sonder-library`, `crates/sonder-server`, `app/src-tauri`, and `app/src`.
- Cross-phase contract aligned: `AlbumSummary.is_hi_res: bool` → `dto::Album.is_hi_res` (`isHiRes` in `bindings.ts`) & `AlbumDto.is_hi_res` (`isHiRes` in `sonder-server`, local-tracks-only).

<!-- slug: album-hires-badge -->
