---
phase: 2
title: "Phase 2: Desktop Integration & Pairing Settings UI"
status: todo
priority: P1
effort: "1d"
dependencies: [1]
---

# Phase 2: Desktop Integration & Pairing Settings UI

## Goal

Wire `sonder-server` into Sonder Desktop (`app/src-tauri`) with safe settings persistence, bounded lifecycle shutdown, Tauri Specta commands, and a Settings section featuring a live TLS-pinned QR pairing code and paired-device revocation in both English and Vietnamese.

## Files to Create / Modify

- Modify: `app/src-tauri/Cargo.toml` (add `sonder-server.workspace = true`, lightweight SVG QR generator crate `qrcode` with default features disabled)
- Modify: `app/src-tauri/src/art.rs` (delegate validation to `ArtCache::validated_thumbnail_path` from Phase 1)
- Create: `app/src-tauri/src/mobile_server.rs` (manages `ServerHandle`, LAN + Tailscale IPv4 detection, pairing QR payload `sonder://pair?host=...&port=...&code=...&fp=...&name=...` + inline SVG generation, paired device list & revocation)
- Modify: `app/src-tauri/src/settings.rs` *(Red Team #10)*: add `MobileServerSetting { enabled: bool, port: u16, server_name: Option<String> }` (default `enabled: false`, `port: 48210`)
- Modify: `app/src-tauri/src/state.rs` *(Red Team #4, #8)*: add `mobile_tokens: PathBuf` and `mobile_cert_dir: PathBuf` to `AppPaths`, hold `mobile_server: Mutex<MobileServerManager>` and `lyrics_online: Arc<AtomicBool>` synced on `update_settings`; start server after `Library::open` migrations finish (via `ServerHandle`'s dedicated Tokio thread) only when `settings.mobile_server.enabled == true`
- Modify: `app/src-tauri/src/main.rs` *(Red Team #8, #10)*: register mobile server commands in Specta builder and call `state.stop_mobile_server()` (1s timeout + mDNS unregister) inside `tauri::RunEvent::Exit`
- Modify: `app/src-tauri/src/mini.rs` *(Red Team #11)*: keep app alive or surface a clear notice when closing the main window while Mobile Streaming is enabled so active Android streams are not silently killed
- Modify: `app/src-tauri/src/commands.rs` & `app/src-tauri/src/dto.rs` (expose Specta commands: `mobile_server_status`, `mobile_server_set_enabled`, `mobile_server_set_port`, `mobile_server_new_pairing_qr`, `mobile_server_revoke_device`)
- Modify: `app/src/lib/bindings.ts` *(Red Team #10)*: regenerate via `SONDER_UPDATE_BINDINGS=1 cargo test -p sonder-app typescript_bindings_are_up_to_date`
- Modify: `app/src/lib/app.svelte.ts` *(Red Team #5)*: route `mobileServerSetEnabled` / `mobileServerSetPort` through `settingsQueue` and update `this.settings.mobileServer` on success (mirroring `selectDevice`) so subsequent `settingsSet` calls never clobber mobile server settings
- Create: `app/src/components/MobileServerSettingsSection.svelte` (glass card following `DESIGN.md`: enable toggle, LAN HTTPS URL/port, generated SVG QR code with 5-minute expiry countdown, paired devices list with revoke button)
- Modify: `app/src/components/SettingsView.svelte` (mount `MobileServerSettingsSection`)
- Modify: `app/src/lib/locales/en.ts` & `app/src/lib/locales/vi.ts` (full EN/VI copy for Mobile Streaming settings)

## Implementation Steps

1. **Extend Desktop Settings, Paths & `lyrics_online` Sync:**
   - Add `MobileServerSetting { enabled, port, server_name }` to `settings.rs` (`enabled: false`, `port: 48210`).
   - Add `mobile_tokens` (`dirs.config_dir().join("mobile_tokens.json")`) and `mobile_cert_dir` (`dirs.config_dir().join("mobile_tls")`) to `AppPaths`.
   - Maintain an `Arc<AtomicBool>` mirroring `settings.lyrics_online` updated whenever `update_settings` runs, so `sonder-server` always honors the user's privacy setting live.
2. **Integrate `MobileServerManager` (`mobile_server.rs`) & Clean Shutdown:**
   - Open `Library::open_read_only(&paths.db, &paths.art)` *after* `AppState::open`'s `Library::open` has finished migrations.
   - Detect non-loopback LAN IPv4 addresses (plus Tailscale `100.x` if present) and embed the TLS SPKI SHA-256 fingerprint (`fp=`) and 256-bit one-time pairing secret (`code=`) into the inline SVG QR payload.
   - Wire `state.stop_mobile_server()` into `tauri::RunEvent::Exit` (`main.rs:273`) with a 1s bounded drain + immediate mDNS unregistration.
   - Update `mini.rs` close behavior (or add a clear status indicator) so closing the window while Mobile Streaming is active warns or minimizes instead of silently dropping active Android streams.
3. **Sync Frontend Settings & Regenerate Bindings:**
   - Register all 5 Specta commands in `main.rs` and run `SONDER_UPDATE_BINDINGS=1 cargo test -p sonder-app typescript_bindings_are_up_to_date`.
   - Add `setMobileServerEnabled` / `setMobileServerPort` methods on `App` (`app.svelte.ts`) serialized through `settingsQueue` to keep `this.settings.mobileServer` synchronized.
4. **Build Settings UI (`MobileServerSettingsSection.svelte`):**
   - Follow `DESIGN.md` tokens (`--soft`, `--hairline`, `--ok` dot when running, `--warn` on port bind error) and `reducedMotion()`.
   - Provide Enable toggle, LAN address/port, "Pair Android device" button revealing SVG QR (5-minute countdown + regenerate), and paired devices list with Revoke action.
   - Add full EN & VI strings in `en.ts` and `vi.ts`.

## Todo

- [ ] Add `MobileServerSetting` (`enabled`, `port`, `server_name`) to `settings.rs` and paths + `lyrics_online` atomic to `state.rs`
- [ ] Implement `app/src-tauri/src/mobile_server.rs` using `Library::open_read_only` and inline SVG QR with TLS fingerprint
- [ ] Wire Specta commands, `RunEvent::Exit` bounded shutdown, and `mini.rs` close-handling
- [ ] Regenerate `app/src/lib/bindings.ts` with `SONDER_UPDATE_BINDINGS=1` and sync `app.svelte.ts` `settingsQueue`
- [ ] Build `MobileServerSettingsSection.svelte`, mount in `SettingsView.svelte`, and add EN/VI translations
- [ ] Run full Desktop verification (`cargo test --workspace`, `pnpm --dir app check`, `pnpm --dir app test`, `pnpm --dir app build`)

## Success Criteria

- Toggling Mobile Streaming on in Sonder Desktop starts `sonder-server` over HTTPS, displays a valid TLS-pinned QR code, and survives subsequent unrelated `SettingsView` edits without being clobbered.
- Quitting Sonder Desktop exits cleanly within ~1s and unregisters mDNS without hanging even while a client stream is open.
- `cargo test --workspace`, `pnpm --dir app check`, `pnpm --dir app test`, and `pnpm --dir app build` all pass cleanly.
