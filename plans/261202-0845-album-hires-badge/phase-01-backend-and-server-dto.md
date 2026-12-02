# Phase 1: Library Query, Tauri DTO & sonder-server Contract

## Objective

Compute `is_hi_res: bool` accurately in `sonder-library`, expose it as `isHiRes` on Tauri's `Album` DTO (`app/src/lib/bindings.ts`) and `sonder-server`'s `AlbumDto`, and cover edge cases with Rust unit and integration tests.

## Files to Touch

- `crates/sonder-library/src/query.rs` (`AlbumSummary`, `ALBUM_SELECT`, `album_row`)
- `crates/sonder-library/tests/library.rs` (new Hi-Res aggregation & `fakeHiRes`/staleness tests)
- `crates/sonder-server/src/routes/library.rs` (`AlbumDto`, `local_album_stats`, `apply_local_album_stats`, `album_detail`)
- `crates/sonder-server/tests/api_integration.rs` (verify `isHiRes` in JSON responses and Gdrive filtering)
- `app/src-tauri/src/dto.rs` (`Album`, `From<AlbumSummary> for Album`)
- `app/src/lib/bindings.ts` (regenerated via `SONDER_UPDATE_BINDINGS=1`)

## Implementation Steps

1. **Add `is_hi_res: bool` to `AlbumSummary` (`crates/sonder-library/src/query.rs:23-38`):**
   - Update `ALBUM_SELECT` (`query.rs:133-138`) to compute an integer `0`/`1` column (index `10`) using `MAX(CASE WHEN ... THEN 1 ELSE 0 END)`:
     - **If Option A (matches `app/src/lib/format.ts:80`):**
       ```sql
       MAX(CASE
           WHEN coalesce(t.bits, 0) > 16 OR t.rate > 48000 OR t.codec IN ('dsf', 'dff')
           THEN 1 ELSE 0
       END)
       ```
       No `quality_checks` join needed.
     - **If Option B (strict JAS-aligned + `fakeHiRes` suppression):**
       Add `LEFT JOIN quality_checks q ON q.path = t.path AND q.mtime = t.mtime AND q.size = t.size` to `ALBUM_SELECT` (`quality_checks.path` is `PRIMARY KEY` per `0005_quality.sql:6`, so 0..1 row per track; `count(t.id)` and `sum(t.duration_ms)` stay exact):
       ```sql
       MAX(CASE
           WHEN ((coalesce(t.bits, 0) >= 24 AND t.rate >= 88200) OR t.codec IN ('dsf', 'dff'))
                AND coalesce(q.verdict, '') != 'fakeHiRes'
           THEN 1 ELSE 0
       END)
       ```
       *(Note: use `>= 96000` instead of `>= 88200` if strict JAS 96 kHz is preferred; `88200` includes 88.2 kHz / 24-bit masters.)*
   - Read `row.get::<_, i64>(10)? != 0` in `album_row` (`query.rs:203-216`).
   - Verify all callers of `ALBUM_SELECT` (`albums_page`, `album`, `artist` in `query.rs`, and `recent_albums` in `history.rs:300-318`) require no SQL changes beyond `ALBUM_SELECT` + `album_row`.

2. **Expose `is_hi_res` on `sonder-server` `AlbumDto` (`crates/sonder-server/src/routes/library.rs:91-119`):**
   - Add `pub is_hi_res: bool` to `AlbumDto` (`#[serde(rename_all = "camelCase")]` serializes as `"isHiRes"`).
   - **Red-Team Fix (Gdrive isolation):** In `local_album_stats` (`library.rs:536-549`), extend the tuple to `(u32, u64, bool)` tracking whether any `TrackSource::Local` track in that album satisfies the chosen Hi-Res rule (including `track.quality.as_ref().is_some_and(|q| q.verdict == "fakeHiRes")` if Option B). Apply it in `apply_local_album_stats` (`library.rs:551-560`) and in `album_detail` (`library.rs:339-342`) so hidden `TrackSource::Gdrive` tracks never mark a local-only album as `isHiRes: true`.

3. **Expose `is_hi_res` on Tauri `dto::Album` (`app/src-tauri/src/dto.rs:395-423`) & regenerate bindings:**
   - Add `pub is_hi_res: bool` to `dto::Album` and map `is_hi_res: a.is_hi_res` in `From<AlbumSummary> for Album`.
   - Run `SONDER_UPDATE_BINDINGS=1 cargo test -p sonder typescript_bindings_are_up_to_date` (`app/src-tauri/src/main.rs:296-311`) to update `app/src/lib/bindings.ts` cleanly.

4. **Add targeted Rust tests:**
   - `crates/sonder-library/tests/library.rs`: test CD-only (16/44.1 FLAC), Hi-Res PCM, DSD (`dsf`/`dff`), `NULL` `bits`, mixed-format album (1 CD + 1 Hi-Res track), and (if Option B) `fakeHiRes` suppression + stale `quality_checks` `(mtime, size)` mismatch still showing Hi-Res until re-checked.
   - `crates/sonder-server/tests/api_integration.rs`: verify `isHiRes` boolean on `/api/v1/library/albums` and `/api/v1/library/albums/{id}` and confirm a mixed local-CD + Gdrive-Hi-Res album reports `isHiRes: false` over LAN.

## Acceptance Criteria

- [ ] `cargo test --workspace` passes with all new and existing `sonder-library`, `sonder-server`, and `sonder` (`typescript_bindings_are_up_to_date`) tests green.
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` exits 0.
- [ ] `AlbumSummary`, `dto::Album`, `bindings.ts`, and `AlbumDto` all expose `is_hi_res` / `isHiRes` consistently.
