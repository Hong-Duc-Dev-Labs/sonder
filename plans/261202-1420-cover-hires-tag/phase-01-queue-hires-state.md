# Phase 1: QueueItem Hi-Res State & Bindings

## Goal

Expose an authoritative `isHiRes: boolean` field on `QueueItem` (`app/src-tauri/src/dto.rs` → `app/src/lib/bindings.ts`) covering library tracks, external OS file opens (`player_open_paths`), and restored playback sessions (`session.rs` / `state.rs`), with `fakeHiRes` suppression.

## Codebase Findings (`file:line`)

- `QueueItem` (`app/src-tauri/src/dto.rs:906-921`) derives `#[derive(Debug, Clone, Serialize, Type)]` (`#[serde(rename_all = "camelCase")]`). It has two constructors:
  1. `QueueItem::new(entry_id: u32, t: &TrackItem)` (`dto.rs:924-938`) — called from:
     - `play_or_enqueue` (`app/src-tauri/src/commands.rs:416`)
     - `play_next` (`app/src-tauri/src/commands.rs:491`)
     - `refresh_queue` (`app/src-tauri/src/commands.rs:816`)
     - `player_open_paths` library hit (`app/src-tauri/src/commands.rs:1346`)
     - `AppState::new` session restore library hit (`app/src-tauri/src/state.rs:239`)
  2. `QueueItem::from_external(entry_id: u32, path: &Path)` (`dto.rs:941-984`) — called from:
     - `player_open_paths` external file (`app/src-tauri/src/commands.rs:1347`)
     - `AppState::new` session restore external file (`app/src-tauri/src/state.rs:241`)
- `SavedSession` (`app/src-tauri/src/session.rs:15-23`) uses `#[serde(default, rename_all = "camelCase")]` and persists only `version, paths, index, elapsed_ms, repeat` — `QueueItem` is never serialized into `session.json`, so adding `pub is_hi_res: bool` to `QueueItem` is 100% backwards-compatible with existing `session.json` files.
- `sonder_library::is_track_hi_res(&AudioInfo, Option<&TrackQuality>)` (`crates/sonder-library/src/query.rs:43-48`) defines the canonical rule: `(bits > 16 || rate > 48_000 || codec.is_dsd()) && verdict != "fakeHiRes"`.
- `QualityCheckedEvent` (`app/src-tauri/src/quality.rs:385-390`) updates `app.qualityBadges[trackId]` in `app/src/lib/app.svelte.ts:724-728` without calling `refresh_queue`.

## Changes Required

1. **`app/src-tauri/src/dto.rs`**:
   - Add `TrackItem::is_hi_res(&self) -> bool` using the canonical threshold (`self.bits.is_some_and(|b| b > 16) || self.rate > 48_000 || matches!(self.codec.as_str(), "dsf" | "dff")`) and suppressing `self.quality.is_some_and(|q| q.verdict == sonder_quality::Verdict::FakeHiRes)`.
   - Add `pub is_hi_res: bool` to `QueueItem` (`dto.rs:908`).
   - Populate `is_hi_res: t.is_hi_res()` in `QueueItem::new` (`dto.rs:924`).
   - Populate `is_hi_res: meta.as_ref().is_some_and(|m| sonder_library::is_track_hi_res(&m.audio, None))` in `QueueItem::from_external` (`dto.rs:941`).
2. **`app/src/lib/bindings.ts`**:
   - Regenerate TypeScript bindings by running `SONDER_UPDATE_BINDINGS=1` on the `app/src-tauri` test `typescript_bindings_are_up_to_date` (`app/src-tauri/src/main.rs:303-311`) so `QueueItem` includes `isHiRes: boolean`.
3. **Unit Tests (`app/src-tauri/src/dto.rs` or `tests`)**:
   - Add Rust unit tests verifying `QueueItem::new` for 24/44.1 PCM (`true`), 16/44.1 PCM (`false`), DSD (`true`), and 24/96 flagged `Verdict::FakeHiRes` (`false`).

## Acceptance Criteria

- [ ] `QueueItem` carries `is_hi_res: bool` across all 5 `QueueItem::new` call sites and both `QueueItem::from_external` call sites.
- [ ] Existing `session.json` files restore cleanly and populate `is_hi_res` per track.
- [ ] `SONDER_UPDATE_BINDINGS=1 cargo test --manifest-path app/src-tauri/Cargo.toml typescript_bindings_are_up_to_date` updates `app/src/lib/bindings.ts` and subsequent `cargo test --workspace` passes without `SONDER_UPDATE_BINDINGS`.
