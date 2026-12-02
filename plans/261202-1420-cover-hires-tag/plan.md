---
title: "Cover Hi-Res Audio Tag (AlbumView & NowPlayingView)"
description: "Propagate per-track Hi-Res status onto QueueItem and display the bundled Hi·Res AUDIO tag on AlbumView and NowPlayingView without breaking cover morphs, DiscFlight, or vinyl/stage modes."
status: done
priority: P2
effort: "~0.5 day"
branch: hongducdev/plan-red-team-review
tags: [feature, dto, ui, desktop, animations]
blockedBy: []
blocks: []
created: 2026-12-02
---

# Cover Hi-Res Audio Tag (`AlbumView` & `NowPlayingView`)

## Overview

Extend the bundled **Hi·Res AUDIO** tag (`app/src/assets/hi-res-audio.jpg`, added in `20aac60`) from `AlbumCard` into `AlbumView` (`app/src/components/AlbumView.svelte`) and `NowPlayingView` (`app/src/components/NowPlayingView.svelte`), backed by an authoritative `isHiRes` field on `QueueItem` (`app/src-tauri/src/dto.rs`) with `fakeHiRes` suppression and live `QualityCheckedEvent` reactivity.

## Owner Decision Points (Locked: Option C — Hybrid)

> **Locked by Owner:** **Option C (Hybrid)** — Top-right cover corner (`top: 12px; right: 12px;`) using `app/src/assets/hi-res-audio.jpg` inside `AlbumView.svelte` `.art` and `NowPlayingView.svelte` `.square-art-box` (square cover mode), plus inline `22px × 22px` `hi-res-audio.jpg` tag inside `NowPlayingView.svelte` `.title-row` when `coverStyle === "vinyl"` and inside `.dock-title-row` when in Stage mode (`activeTab === "stage"`).

| Option | `AlbumView.svelte` | `NowPlayingView.svelte` (Square) | `NowPlayingView.svelte` (Vinyl / Stage) | Trade-off |
|---|---|---|---|---|
| **A. Cover Corner (Top-Right)** | Inside `.art` (`top: 12px; right: 12px;`) | Inside `.square-art-box` (`top: 12px; right: 12px;`) | Not shown on turntable/dock (or hidden in vinyl) | Matches "sticker on cover" look; avoids bottom-right *Parental Advisory* collision; absent in vinyl mode |
| **B. Inline Metadata Row** | In `.facts` beside `.badge.accent` | In `.title-row` beside `.codec-chip` & `.np-fav` | In `.title-row` (vinyl) + `.dock-title-row` (stage) | Zero artwork occlusion; consistent across square, vinyl, and stage; matches `AlbumCard.svelte` |
| **C. Hybrid (Recommended)** | Inside `.art` (`top: 12px; right: 12px;`) | Inside `.square-art-box` (`top: 12px; right: 12px;`) | Inline in `.title-row` (vinyl) & `.dock-title-row` (stage) | Cover sticker feel on square art + full visibility in vinyl & stage modes |

> Note: Bottom-right corner on cover art is explicitly **not recommended** because explicit-content / *Parental Advisory* labels (e.g., *After Hours*) sit in the bottom-right corner of the artwork.

## Architecture & Extension Trace

- **Backend Truth (`QueueItem.is_hi_res`):** `QueueItem` (`app/src-tauri/src/dto.rs:906-921`) gains `pub is_hi_res: bool`, populated in `QueueItem::new` (`dto.rs:924`) via `TrackItem::is_hi_res()` (matching `sonder_library::is_track_hi_res` at `crates/sonder-library/src/query.rs:43-48` with `Verdict::FakeHiRes` suppression) and in `QueueItem::from_external` (`dto.rs:941`) from `sonder_library::read_file(path)` (`m.audio`).
- **Frontend Derivation:**
  - `AlbumView.svelte:18-20`: Use `header?.isHiRes ?? false` immediately while `info === undefined`, then reconcile with `info.tracks.some((tr) => isHiRes({ ...tr, quality: app.qualityBadge(tr) }))` once loaded.
  - `NowPlayingView.svelte`: Derive `npHiRes` from `item.isHiRes` suppressed by live `app.qualityBadges[item.trackId]?.verdict === "fakeHiRes"`, with a `SourceInfo` / `signalPath.mode` fallback only for non-library tracks (`item.trackId === 0`) whose external header could not be read.
- **Extension Trace (`TurntableStage` & `Stage` Dock):** Under Option B or C, `TurntableStage` (`coverStyle === "vinyl"`) and `.stage-dock` (`activeTab === "stage"`) reuse the same `npHiRes` derived boolean in `.title-row` / `.dock-title-row` without duplicating `hiRes` logic or altering `TurntableStage.svelte` platter/tonearm geometry.

## Phases

| # | Phase | Status |
|---|---|---|
| 1 | [Phase 1: QueueItem Hi-Res State & Bindings](./phase-01-queue-hires-state.md) | Done |
| 2 | [Phase 2: AlbumView & NowPlayingView Hi-Res Tag UI](./phase-02-album-and-now-playing-ui.md) | Done |

## Success Criteria

- [ ] `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings` pass (including `typescript_bindings_are_up_to_date` after `SONDER_UPDATE_BINDINGS=1`).
- [ ] `pnpm --dir app check` and `pnpm --dir app test` exit 0.
- [ ] Visual & motion verification across `1280px`, `900px`, and `640px`: no clipping during `AlbumCard -> AlbumView` `view-transition-name: album-art` morph, `NowPlayingView` WAAPI `playEnterAnimation`/`playExitAnimation`, or `DiscFlight` handoff (`class:landing`).

## Red Team Review

### Session — 2026-12-02 (Adversarial 4-Lens Review)
**Findings:** 7 (7 accepted, 0 rejected)
**Severity breakdown:** 2 Critical, 4 High, 1 Medium

| # | Finding (with `file:line` evidence) | Severity | Disposition | Applied To |
|---|---|---|---|---|
| 1 | `NowPlayingView.svelte:1098-1105` defines `.square-art-box` with `overflow: hidden` and `border-radius: 18px` but **no `position: relative`**. Any `position: absolute` corner tag placed inside `.square-art-box` will position against an ancestor instead of the cover. | Critical | Accept | Phase 2 |
| 2 | `NowPlayingView.svelte:1107-1110` hides `.square-art-box.landing` (`opacity: 0`) during `DiscFlight`, and `NowPlayingView.svelte:276-302, 373-393` animates `transform` on `.square-art-box` during enter/exit. A tag placed outside `.square-art-box` (e.g. sibling in `.visual-wrapper` at `L674`) would float motionless during `DiscFlight` and `playEnterAnimation`/`playExitAnimation`. | Critical | Accept | Phase 2 |
| 3 | `app/src-tauri/src/session.rs:15-23` (`SavedSession` with `#[serde(default)]`) persists `paths: Vec<String>`, NOT `QueueItem`, and `app/src-tauri/src/state.rs:238-242` reconstructs `QueueItem` on startup via `QueueItem::new` / `QueueItem::from_external`. However, `TrackItem` (`dto.rs:457-482`) has `codec: String` while `is_track_hi_res` (`query.rs:43-48`) takes `AudioInfo`; duplicating threshold logic without matching `"dsf" \| "dff"` + `Verdict::FakeHiRes` would diverge on DSD or `fakeHiRes` tracks. | High | Accept | Phase 1 |
| 4 | `NowPlayingView.svelte:37-42` `SourceInfo` (`rate, bits, channels`) lacks `codec` and `fakeHiRes`. Using `SourceInfo` as a fallback for library tracks (`item.trackId > 0`) would re-promote a `fakeHiRes` track to Hi-Res when `item.isHiRes` is `false`. Fallback must be gated to `!item.isHiRes && item.trackId === 0` (external/unindexed files). | High | Accept | Phase 1, Phase 2 |
| 5 | `app/src-tauri/src/quality.rs:385-390` emits `QualityCheckedEvent` and `app/src/lib/app.svelte.ts:724-728` updates `app.qualityBadges[trackId]`, without calling `refresh_queue`. Both `AlbumView.svelte:20` and `NowPlayingView.svelte:28` must read `app.qualityBadges` reactively so flagging `fakeHiRes` updates the tag immediately. | High | Accept | Phase 1, Phase 2 |
| 6 | `AlbumView.svelte:63` puts `view-transition-name: album-art` on `.art`, whereas `AlbumCard.svelte:30` has no badge inside `.art`. Placing the tag inside `.art` means the tag cross-fades in during the cover morph; placing it inside `.sleeve` (`L61`) requires `z-index` above `.record` (`L153-159`, `translateX(30%)`) and hides cleanly with `.art`? No—if inside `.art` with `pointer-events: none; z-index: 2`, it stays locked to the sleeve geometry at all container widths (`@container (max-width: 760px)` at `L237`). | High | Accept | Phase 2 |
| 7 | `app/src-tauri/src/main.rs:303-311` fails `typescript_bindings_are_up_to_date` if `QueueItem` (`dto.rs:908`) is modified without regenerating `app/src/lib/bindings.ts:899-912` via `SONDER_UPDATE_BINDINGS=1`. | Medium | Accept | Phase 1 |

### Whole-Plan Consistency Sweep
- All `file:line` citations verified against current `hongducdev/plan-red-team-review` HEAD (`20aac60`).
- Cross-phase contract aligned: `QueueItem.is_hi_res: bool` (`dto.rs`) → `QueueItem.isHiRes: boolean` (`bindings.ts`) → `AlbumView.svelte` & `NowPlayingView.svelte` (plus `TurntableStage` / `Stage` dock trace).
- No source code (`crates/`, `app/src/`) modified during planning.

### Addendum — Sharp Corners (`border-radius: 0`) & Critical Review Check (2026-12-02)
- **Complete `app/src/` inventory:** Every occurrence of `hi-res-audio.jpg`, `hires-badge`, `hires-cover-tag`, and `hires-inline-tag` in `app/src/` is accounted for across 4 CSS rules in 3 components:
  - `app/src/components/AlbumCard.svelte` (`.hires-badge`: `border-radius: 4px` → `0`)
  - `app/src/components/AlbumView.svelte` (`.hires-cover-tag`: `border-radius: 6px` → `0`)
  - `app/src/components/NowPlayingView.svelte` (`.hires-cover-tag`: `border-radius: 6px` → `0`, `.hires-inline-tag`: `border-radius: 4px` → `0`; used in both stage dock `.dock-title-row` and vinyl `.title-row`)
- **Clipping check in `NowPlayingView.svelte` `.square-art-box`:** `.square-art-box` has `border-radius: 18px; overflow: hidden;` and `.hires-cover-tag` is positioned at `top: 12px; right: 12px;`. At `(12, 12)` inset from the top-right corner, the badge's sharp outer corner is at distance $\sqrt{(18 - 12)^2 + (18 - 12)^2} = \sqrt{72} \approx 8.49\text{px}$ from the corner arc center `(18, 18)`, which is strictly less than the `18px` radius (`8.49px < 18px`). The sharp top-right corner lies well inside the rounded cover frame and is not clipped.
