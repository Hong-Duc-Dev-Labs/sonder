# Phase 2: AlbumView & NowPlayingView Hi-Res Tag UI

## Goal

Render the bundled **Hi·Res AUDIO** tag (`app/src/assets/hi-res-audio.jpg`) in `AlbumView.svelte` and `NowPlayingView.svelte` according to the owner's selected placement option, while preserving `view-transition-name: album-art`, `DiscFlight`, WAAPI enter/exit animations, and `TurntableStage` / `Stage` dock behavior.

## Codebase Findings (`file:line`)

- **`AlbumView.svelte`**:
  - `header` (`L18`) reads `app.albumPreview.get(id)` immediately while `info === undefined`; `Album` already has `isHiRes: boolean` (`bindings.ts:293`).
  - `hiRes` (`L20`) currently ignores `header?.isHiRes` while loading (`info ? info.tracks.some(isHiRes) : false`) and ignores live `app.qualityBadge(tr)`.
  - `.sleeve` (`L61-66, 148-166`) contains `.record` (`position: absolute; transform: translateX(30%)`) and `.art` (`position: relative; view-transition-name={app.morphAlbumId === album.id ? "album-art" : undefined}`).
  - `.facts` (`L76-79`) holds the metadata string and `<span class="badge" class:accent={hiRes}>{quality}</span>`.
- **`NowPlayingView.svelte`**:
  - `.visual-wrapper` (`L674-688`) switches between `<TurntableStage />` (`coverStyle === "vinyl"`) and `.square-art-box` (`coverStyle === "square"`).
  - `.square-art-box` (`L1098-1105`) has `border-radius: 18px; overflow: hidden;` and **NO `position: relative`**.
  - `playEnterAnimation` (`L276-302`) and `playExitAnimation` (`L373-393`) animate `transform` on `.record-slot, .square-art-box, .dock-art`.
  - `.square-art-box.landing` and `.dock-art.landing` (`L1107-1110`) set `opacity: 0` during `DiscFlight`.
  - `.title-row` (`L691-709, 1118-1155`) holds `h1.track-title`, `.codec-chip`, and `.np-fav`.
  - `.stage-dock` (`L575-608, 1409-1430`) holds `.dock-art` (`52px × 52px`) and `.dock-title-row` (`dock-title` + `.codec-chip`).

## Changes Required

1. **`AlbumView.svelte`**:
   - Import `hiResBadge from "../assets/hi-res-audio.jpg"`.
   - Update `hiRes` (`L20`) to:
     `info ? info.tracks.some((tr) => isHiRes({ ...tr, quality: app.qualityBadge(tr) })) : (header?.isHiRes ?? false)`
   - Render `<img class="hires-badge" src={hiResBadge} alt="" title={t("album.hiResTitle")} aria-hidden="true" ... />`:
     - Under **Option A / C**: inside `.art` (`top: 12px; right: 12px; position: absolute; z-index: 2; pointer-events: none; width: 38px; height: 38px; border-radius: 6px; box-shadow: 0 4px 12px rgb(0 0 0 / 0.55);`).
     - Under **Option B**: inline inside `.facts` (`width: 24px; height: 24px; border-radius: 4px; flex-shrink: 0;`).

2. **`NowPlayingView.svelte` (and Extension Trace: `TurntableStage` / `Stage` dock)**:
   - Import `hiResBadge from "../assets/hi-res-audio.jpg"`.
   - Derive `npHiRes`:
     - Return `false` if `!item`.
     - Return `false` if `item.trackId > 0 && app.qualityBadges[item.trackId]?.verdict === "fakeHiRes"`.
     - Return `true` if `item.isHiRes`.
     - Fallback only when `item.trackId === 0` (external/unindexed file): return `true` if `(app.player.source && (app.player.source.bits > 16 || app.player.source.rate > 48_000)) || path?.mode === "dop" || path?.mode === "nativeDsd"`.
   - If **Option A / C**:
     - Add `position: relative;` to `.square-art-box` (`L1098`).
     - Render `<img class="hires-cover-tag" ... />` inside `.square-art-box` (`top: 12px; right: 12px; position: absolute; z-index: 2; pointer-events: none;`) so it moves with `playEnterAnimation`/`playExitAnimation` and hides with `.square-art-box.landing`.
   - If **Option B / C (Extension Trace for Vinyl & Stage)**:
     - Render inline `22px × 22px` `hiResBadge` in `.title-row` (`L691-709`) — under Option C, gated to `coverStyle === "vinyl"` (or always in `.title-row` under Option B) — and in `.dock-title-row` (`L590-593`) for Stage mode, with `flex-shrink: 0` so `.track-title` / `.dock-title` ellipsis truncation stays intact.

## Acceptance Criteria

- [ ] `AlbumView.svelte` shows the Hi-Res tag immediately from `header.isHiRes` during load and reconciles with `info.tracks` + `app.qualityBadges`.
- [ ] `NowPlayingView.svelte` shows the Hi-Res tag for Hi-Res library tracks, external Hi-Res files, and DSD tracks, and suppresses it for `fakeHiRes`.
- [ ] `.square-art-box` has `position: relative`, and cover enter/exit WAAPI animations + `DiscFlight` handoff show zero clipping or floating-badge flicker.
- [ ] `pnpm --dir app check` and `pnpm --dir app test` exit 0.
- [ ] Responsive check at `1280px`, `900px`, and `640px` confirms zero horizontal overflow and clean title truncation.
