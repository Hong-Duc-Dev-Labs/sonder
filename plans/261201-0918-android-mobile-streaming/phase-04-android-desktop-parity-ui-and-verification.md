---
phase: 4
title: "Phase 4: Desktop-Parity Visual Polish & Full Verification"
status: todo
priority: P1
effort: "1.5d"
dependencies: [3]
---

# Phase 4: Desktop-Parity Visual Polish & Full Verification

## Goal

Bring the Android Now Playing experience to visual and tactile parity with Sonder Desktop (`AmbientBackdrop`, `VinylDisc` + `Tonearm`, `DiscFlight` spring transition, `LyricStage`, `SignalPath` sheet, Queue sheet) and verify the full Desktop + Android system end-to-end.

## Files to Create / Modify

- Create: `android/app/src/main/java/dev/sonder/mobile/ui/components/AmbientBackdrop.kt` (dynamic nebula washes driven by track `artColors` `#rrggbb` hex strings over `#000000`, AGSL `RuntimeShader` on API 33+ with smooth radial-gradient fallback on API 29–32)
- Create: `android/app/src/main/java/dev/sonder/mobile/ui/components/VinylTurntable.kt` (`VinylDisc` with micro-groove specular highlight + continuous angular velocity ramp, hydraulic `Tonearm` cueing angle bound to play/pause & track progress, optional Cover-only toggle matching Desktop `CoverStyle`)
- Create: `android/app/src/main/java/dev/sonder/mobile/ui/components/NowPlayingSheet.kt` *(Red Team #11)*: full-screen stage with `DiscFlight`-inspired spring transition $\zeta = 0.58$ from `MiniPlayerBar`, `SonderFiguresFont` tabular-figure `SeekBar`, `FormatBadges`, play/pause/prev/next/repeat/shuffle controls, and **read-only** favorite indicator in v1 (keeping `sonder-server` strictly read-only on SQLite; favorite mutation deferred to v2)
- Create: `android/app/src/main/java/dev/sonder/mobile/ui/components/LyricStage.kt` (synced LRC lyric view with smooth active-line focus, tap-to-seek, and `reducedMotion` / animator-duration-scale respect)
- Create: `android/app/src/main/java/dev/sonder/mobile/ui/components/SignalPathSheet.kt` (bottom sheet displaying Source format/bit-depth/sample-rate → Transport TLS LAN Lossless Stream → Android Audio Output [USB Bit-Perfect `#6fcf97` vs OS Mixer `#f2c94c`])
- Create: `android/app/src/main/java/dev/sonder/mobile/ui/components/QueueSheet.kt` (upcoming queue list with tap-to-jump and remove/reorder)
- Modify: `android/app/src/main/res/values/strings.xml` & `android/app/src/main/res/values-vi/strings.xml` (full EN/VI localization matching Desktop)
- Modify: `README.md` (brief Android Companion setup & pairing guide)

## Implementation Steps

1. **Implement `AmbientBackdrop`:**
   - Parse `#rrggbb` `artColors` from `sonder-server` and crossfade smoothly between tracks.
   - Maintain WCAG 2.1 AA contrast ($\ge 5.3:1$ on glass, $\ge 10.6:1$ on canvas) with subtle top/bottom scrims.
2. **Implement `VinylDisc` & `Tonearm` (`VinylTurntable.kt`):**
   - Draw concentric micro-grooves, center album art label, specular reflection band, and smooth spin-up/spin-down inertia on Compose `Canvas`.
   - Animate `Tonearm` pivot angle smoothly between parked, lead-in, and current track progress; support user toggle between Vinyl and Cover display modes.
3. **Implement `NowPlayingSheet`, `LyricStage`, `SignalPathSheet`, `QueueSheet`:**
   - Wire ballistic/spring transition (`dampingRatio = 0.58f`) between `MiniPlayerBar` and `NowPlayingSheet`.
   - Use `SonderFiguresFont` (`FontFamily.SansSerif` + `tnum`) for all seekbar timestamps and bit-rate/sample-rate labels so digits never jitter.
   - Respect Android's `Settings.Global.ANIMATOR_DURATION_SCALE == 0f` (reduced motion parity with Desktop `reducedMotion()`).
   - Fetch synced lyrics via `GET /api/v1/lyrics/{track_id}` and highlight active line in sync with ExoPlayer position.
   - Show truthful `SignalPathSheet` reflecting TLS LAN lossless transport and whether Android output is USB Bit-Perfect or OS Mixer.
4. **Network Resilience & UX Polish:**
   - Handle PC disconnect/sleep gracefully (clear reconnect banner + one-tap retry, no crash).
   - Verify both English and Vietnamese strings (`values/` and `values-vi/`).
5. **Full System Verification:**
   - Desktop: `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all -- --check`, `pnpm --dir app check`, `pnpm --dir app test`, `pnpm --dir app build`.
   - Android: `./gradlew :app:testDebugUnitTest :app:lintDebug :app:assembleDebug` (and smoke-test on physical Android device or emulator against live Sonder Desktop).

## Todo

- [ ] Implement `AmbientBackdrop.kt` (AGSL API 33+ + radial gradient fallback from `#rrggbb` `artColors`)
- [ ] Implement `VinylTurntable.kt` (`VinylDisc` + `Tonearm` + Cover mode toggle)
- [ ] Implement `NowPlayingSheet.kt` (read-only favorite indicator, `SonderFiguresFont` seekbar), `LyricStage.kt`, `SignalPathSheet.kt`, and `QueueSheet.kt`
- [ ] Add reduced-motion guards and full EN/VI Android string resources
- [ ] Run full verification across Rust workspace, Tauri Desktop app, and Android Gradle build

## Success Criteria

- Now Playing on Android visually matches Sonder Desktop (`#000000` canvas, `AmbientBackdrop`, `Momo Trust Sans` + `Momo Signature`, `SonderFiguresFont` tabular counters, `VinylDisc` + `Tonearm`, `LyricStage`, `SignalPath`, glass chrome) at 60/120fps without jank.
- Reduced motion disables spin/spring motion cleanly.
- All automated checks pass across Rust, Svelte/Tauri, and Android (`assembleDebug` + unit tests + lint).
