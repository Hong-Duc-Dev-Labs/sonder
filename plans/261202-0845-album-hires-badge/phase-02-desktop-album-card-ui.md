# Phase 2: Desktop AlbumCard UI, i18n & Layout Verification

## Objective

Render a clean, accessible, truncation-safe **Hi-Res Audio** badge on `AlbumCard.svelte` without breaking `AlbumGrid` virtualization, `Shelf` horizontal scrolling, or `DESIGN.md` visual harmony.

## Files to Touch

- `app/src/components/AlbumCard.svelte` (badge markup & styling)
- `app/src/lib/locales/en.ts` & `app/src/lib/locales/vi.ts` (i18n label/tooltip strings)
- *(Only if Option B is chosen in Phase 1)* `app/src/lib/format.ts:80` & `app/src/components/TrackList.svelte:129` to keep `AlbumView` / `TrackList` consistent with `AlbumCard`

## Implementation Steps

1. **Add i18n strings (`app/src/lib/locales/en.ts`, `app/src/lib/locales/vi.ts`):**
   - Add `"album.hiRes": "Hi-Res Audio"` (or `"Hi-Res"`) and `"album.hiResTitle": "Hi-Res Audio (lossless high-resolution)"` in both `en.ts` and `vi.ts`.

2. **Add the badge to `AlbumCard.svelte` (`app/src/components/AlbumCard.svelte:32-110`):**
   - **Recommended Placement (Inline beside title/artist block, preserving `AlbumGrid.svelte:16` `TEXT_HEIGHT = 56`):**
     Wrap `.title` + `.artist` in a `.meta-text` flex column (`min-width: 0; flex: 1`) inside a horizontal `.meta` row (`display: flex; align-items: center; gap: 8px; width: 100%;`), with the Hi-Res badge (`flex-shrink: 0`) on the right.
     - Keep `.open` as the single button (`AlbumCard.svelte:32-39`) so keyboard/screen-reader focus and the `.open::after` card hit area (`z-index: 1`) remain unified.
     - Set `title={t("album.hiResTitle")}` and `aria-label` (or concise text inside `.open` so screen readers announce e.g. `"Album, Artist, Hi-Res Audio"` without duplicating).
     - *(Alternative Placement — Cover Overlay):* If owner selects cover overlay, place the badge in `.sleeve` (`top: 10px; left: 10px; z-index: 2; pointer-events: none;`) with dark glass scrim `rgb(16 16 19 / 0.8)` and `1px solid var(--hairline)` so it never steals clicks from `.open::after` or clashes with bright covers.
   - **Visual Style (per Owner Decision):**
     - **Style 1 (Classic Gold/Black JAS-style):** Compact stacked or pill micro-badge (`background: #050506; color: #f2c94c; border: 1px solid rgb(242 201 76 / 0.55); font-size: 9.5px; letter-spacing: 0.04em;`) — high contrast (>10:1), unmistakable audiophile cue.
     - **Style 2 (Atmospheric Cosmic Glass):** Compact pill (`background: var(--soft-hover); box-shadow: inset 0 0 0 1px var(--hairline); color: var(--ink); font-size: 10.5px; font-weight: 650; border-radius: var(--r-pill);`) matching `.badge.accent` (`app.css:516-519`).
   - **Motion & Reduced Motion:** Static badge (no new animation); existing `.sleeve` / `.record` hover transitions continue to respect global `reducedMotion()` rules.

3. **Verify `format.ts` / `AlbumView.svelte` / `TrackList.svelte` alignment:**
   - If Option A was chosen, `AlbumCard` (`album.isHiRes`), `AlbumView.svelte:20` (`info.tracks.some(isHiRes)`), and `TrackList.svelte:129` already agree.
   - If Option B was chosen, update `isHiRes` in `app/src/lib/format.ts:80` and `TrackList.svelte:129` (or extract shared `isHiRes` import in `TrackList.svelte`) so album card and album detail never contradict each other.

4. **Desktop Window & Responsive Verification:**
   - Run `pnpm --dir app check` and `pnpm --dir app test`.
   - Visually inspect `HomeView` (Recently Played & Recently Added shelves), `AlbumGrid` (virtualized grid at `176px` min card width), and `ArtistView` at `>= 1280px` (full), `900px–1099px` (tiled rail), and `640px` (split snap) to confirm zero horizontal overflow, zero row-height clipping in `AlbumGrid`, and clean ellipsis truncation on long album/artist names.

## Acceptance Criteria

- [x] `pnpm --dir app check` and `pnpm --dir app test` exit 0.
- [x] `AlbumCard` displays the Hi-Res Audio badge only when `album.isHiRes` is `true`, with WCAG AA contrast and accessible labeling.
- [x] `AlbumGrid` virtualized rows (`TEXT_HEIGHT = 56`) have zero vertical clipping or overlap, and long titles truncate cleanly at `MIN_CARD = 176px`.

## Addendum — Exact Image Badge Replacement (2026-12-02)

- **Asset:** Copy the owner-provided JPEG (`447×447`, JPEG header `FF D8 FF`) to `app/src/assets/hi-res-audio.jpg` and import it statically in `app/src/components/AlbumCard.svelte` (never load external `https://encrypted-tbn0.gstatic.com/...` at runtime; `app/src-tauri/tauri.conf.json` `img-src` allows only `'self' data: sonder-art: http://sonder-art.localhost` and Sonder runs offline).
- **Typecheck:** Verified `app/src/vite-env.d.ts` (`vite/client`) and `app/tsconfig.json` support `.jpg` imports under `pnpm --dir app check`.
- **Layout & Accessibility:** Render `<img class="hires-badge" src={hiResBadge} alt="" title={t("album.hiResTitle")} aria-hidden="true" width="34" height="34" />` (`width: 34px; height: 34px; flex-shrink: 0; border-radius: 4px; object-fit: cover; position: relative; z-index: 2;`) and remove the unused `.hires-top` / `.hires-sub` CSS. This matches `.meta-text` height (~36px), preserves `AlbumGrid.svelte` `TEXT_HEIGHT = 56` and `MIN_CARD = 176px` truncation, and keeps `.open::after` (`z-index: 1`) + `aria-label={openLabel}` intact.
