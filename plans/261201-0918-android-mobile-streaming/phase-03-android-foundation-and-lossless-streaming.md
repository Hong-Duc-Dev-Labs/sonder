---
phase: 3
title: "Phase 3: Android Foundation, Pairing & Lossless Media3 Streaming"
status: todo
priority: P1
effort: "2d"
dependencies: [1, 2]
---

# Phase 3: Android Foundation, Pairing & Lossless Media3 Streaming

## Goal

Scaffold the native Android app in `android/` (Kotlin, Jetpack Compose, Material 3 base customized to `DESIGN.md`, Media3 ExoPlayer) with QR-pinned TLS pairing, mDNS discovery, full local library browsing, and background lossless HTTP Range streaming including Android 14+ USB DAC bit-perfect audio mixer negotiation.

## Files to Create / Modify

- Modify: `.gitignore` (ignore `android/.gradle/`, `android/local.properties`, `android/app/build/`, `android/.idea/`)
- Create: `android/settings.gradle.kts`, `android/build.gradle.kts`, `android/gradle.properties`, `android/gradle/libs.versions.toml` (Kotlin 2.x, Compose BOM, Media3 ExoPlayer + Session + DataSource OkHttp, OkHttp, Kotlinx Serialization, Coil 3, DataStore Preferences, CameraX + ZXing QR decoder)
- Create: `android/app/build.gradle.kts` (`minSdk = 29`, `targetSdk = 35`, `compileSdk = 35`, JDK 17)
- Create: `android/app/src/main/AndroidManifest.xml` *(Red Team #2, #9)*: `android:allowBackup="false"`, `android:usesCleartextTraffic="false"`, permissions (`INTERNET`, `ACCESS_NETWORK_STATE`, `FOREGROUND_SERVICE`, `FOREGROUND_SERVICE_MEDIA_PLAYBACK`, `POST_NOTIFICATIONS`, `CAMERA` optional for QR)
- Create: `android/app/src/main/res/font/` *(Red Team #6)*: commit full multi-script (Latin + Vietnamese) `.ttf` files for `Momo Trust Sans` and `Momo Signature` (sourced from upstream font releases — NOT `.woff2` from `@fontsource*` which `aapt2` rejects)
- Create: `android/app/src/main/java/dev/sonder/mobile/ui/theme/` *(Red Team #6)*:
  - `SonderTokens.kt` (`#000000`, `#f4f4f6`, `#b8b8c0`, `#8f8f99`, `#6fcf97`, `#f2c94c`, `#ff8a80`, glass alphas)
  - `SonderTypography.kt` (`Momo Trust Sans` for UI, `Momo Signature` for wordmark/greetings, and dedicated `SonderFiguresFont = FontFamily.SansSerif` with `fontFeatureSettings = "tnum"` for seekbars/timers/bitrates — matching `app/src/app.css:60-62`)
  - `SonderTheme.kt`
- Create: `android/app/src/main/java/dev/sonder/mobile/data/`
  - `PinnedTlsFactory.kt` *(Red Team #2)*: custom `X509TrustManager` + `HostnameVerifier` verifying the server's exact SHA-256 SPKI fingerprint from the QR code (shared by OkHttp API client, Coil image loader, and Media3 `OkHttpDataSource.Factory`)
  - `SonderApiClient.kt` (OkHttp + Kotlinx Serialization client with `Authorization: Bearer <token>` interceptor; parses `artColors: List<String>` `#rrggbb` and paginated responses)
  - `ServerDiscovery.kt` (Android `NsdManager` for `_sonder._tcp.`)
  - `PairingStore.kt` *(Red Team #9)*: Android Keystore AES-GCM encrypted DataStore (replacing deprecated `EncryptedSharedPreferences`) storing host, port, pinned SHA-256 fingerprint, and bearer token
  - `LibraryRepository.kt` (interface + `RemoteLibraryRepository` implementation — clean seam for future v2 local library)
- Create: `android/app/src/main/java/dev/sonder/mobile/playback/`
  - `PlaybackBackend.kt` (interface for play/pause/seek/queue/state/signalPath — clean seam for future v2 Rust/Oboe backend)
  - `SonderPlaybackService.kt` (Media3 `MediaSessionService` with `ExoPlayer` using `OkHttpDataSource.Factory` bound to the pinned-TLS + Bearer-auth `OkHttpClient`, so zero tokens ever appear in URLs)
  - `UsbBitPerfectHelper.kt` (Android 14+ API 34+ `AudioManager.setPreferredMixerAttributes` requesting `MIXER_BEHAVIOR_BIT_PERFECT` when a USB DAC is attached, reporting actual output path to Signal Path)
- Create: `android/app/src/main/java/dev/sonder/mobile/ui/screens/`
  - `PairScreen.kt` (QR scan extracting host/port/code/fingerprint + mDNS discovered PCs + manual `IP:port` + fingerprint fallback)
  - `HomeScreen.kt` (`Momo Signature` time-of-day greeting, Recently Played, Favorites, Quick shelves)
  - `LibraryScreens.kt` (Paginated Albums grid, Album detail, Artists, Artist detail, Paginated Songs, Playlists, Favorites, Search)
  - `MiniPlayerBar.kt` (floating glass pill docked above bottom navigation)

## Implementation Steps

1. **Bootstrap Gradle Project (`android/`):**
   - Configure Gradle wrapper + `libs.versions.toml` targeting JDK 17 (Temurin 17 installed) and local `ANDROID_HOME`.
   - Update root `.gitignore` for Android build artifacts.
2. **Port `DESIGN.md` Foundations & Valid `.ttf` Fonts (`ui/theme/`):**
   - Commit upstream Latin + Vietnamese `.ttf` files for `Momo Trust Sans` and `Momo Signature` into `res/font/`.
   - Define `SonderTokens`, `SonderTypography` (with `SonderFiguresFont = FontFamily.SansSerif` + `tnum` for all numeric counters), and spring constants ($\zeta = 0.58$, $\omega = 10\text{ rad/s}$).
3. **Implement Pinned-TLS Pairing & Encrypted Storage:**
   - Parse `sonder://pair?host=...&port=...&code=...&fp=...&name=...`, verify server cert against `fp`, call `POST /api/v1/pair`, and store credentials in Keystore-encrypted DataStore (`allowBackup="false"`, `usesCleartextTraffic="false"`).
   - Share the pinned-TLS + Bearer-auth `OkHttpClient` across `SonderApiClient`, Coil artwork requests, and Media3 `OkHttpDataSource.Factory`.
4. **Implement Media3 Lossless Streaming Service:**
   - Configure `SonderPlaybackService` (`MediaSessionService`) for background playback, lock-screen controls, and Bluetooth AVRCP.
   - Stream native FLAC/WAV via HTTP Range and ALAC/AIFF via the server's lossless WAV/PCM stream; display clear informational badges for DSD tracks (`415 dsd_not_supported_v1`).
   - On Android 14+ (API 34+), use `UsbBitPerfectHelper` to request `MIXER_BEHAVIOR_BIT_PERFECT` on USB DACs and expose truthful output status to Signal Path.
5. **Implement Core Screens & Unit Tests:**
   - Build Pair, Home, Library (paginated), Search, and `MiniPlayerBar`.
   - Add unit tests for `PairingUriParser`, `PinnedTlsFactory` fingerprint verification, `SonderApiClient` (MockWebServer), pagination, and `SignalPath` status computation.

## Todo

- [ ] Scaffold `android/` Gradle project with Compose + Media3 (`OkHttpDataSource`) + OkHttp + Coil + DataStore
- [ ] Commit upstream Latin+Vietnamese `.ttf` fonts into `res/font/` and implement `SonderTheme` + `SonderFiguresFont` (`tnum`)
- [ ] Implement `PinnedTlsFactory`, `PairingStore` (Keystore-encrypted DataStore), `SonderApiClient`, `ServerDiscovery`, and `RemoteLibraryRepository`
- [ ] Implement `SonderPlaybackService` (Media3 `MediaSessionService`) and `UsbBitPerfectHelper`
- [ ] Implement Pair, Home, paginated Library, Search screens and floating `MiniPlayerBar`
- [ ] Add unit tests and verify `./gradlew :app:testDebugUnitTest :app:assembleDebug`

## Success Criteria

- `./gradlew :app:testDebugUnitTest :app:assembleDebug` exits 0 cleanly with `usesCleartextTraffic="false"` and `allowBackup="false"`.
- App pairs with running Sonder Desktop via pinned-TLS QR, browses paginated library + covers, and streams lossless FLAC/WAV/ALAC/AIFF continuously in background with instant seek and lock-screen controls.
- On Android 14+ with a USB DAC, `UsbBitPerfectHelper` negotiates bit-perfect mixer attributes when supported and reports accurate status.
