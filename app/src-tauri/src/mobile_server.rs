//! Mobile streaming server lifecycle, LAN/Tailscale IPv4 discovery, SVG QR generation, and
//! typed Tauri Specta commands.

use std::net::Ipv4Addr;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use qrcode::QrCode;
use qrcode::render::svg;
use serde::Serialize;
use sonder_server::{PairedDeviceInfo, ServerConfig, ServerHandle};
use specta::Type;
use tauri::State;

use crate::dto::{AppError, AppResult};
use crate::settings::MobileServerSetting;
use crate::state::{AppPaths, AppState, lock};

/// Paired mobile device metadata exposed to Desktop Settings (never includes token hashes).
#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MobilePairedDevice {
    pub id: String,
    pub name: String,
    pub created_at: i64,
    pub last_used_at: Option<i64>,
}

impl From<PairedDeviceInfo> for MobilePairedDevice {
    fn from(d: PairedDeviceInfo) -> Self {
        Self {
            id: d.id,
            name: d.name,
            created_at: d.created_at,
            last_used_at: d.last_used_at,
        }
    }
}

/// Live status of the embedded mobile streaming HTTPS server.
#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MobileServerStatus {
    pub enabled: bool,
    pub running: bool,
    pub port: u16,
    pub server_name: String,
    pub addresses: Vec<String>,
    pub primary_url: Option<String>,
    pub cert_fingerprint: Option<String>,
    pub devices: Vec<MobilePairedDevice>,
    pub error: Option<String>,
}

/// Newly generated one-time pairing payload and inline SVG QR code.
#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MobilePairingQr {
    pub uri: String,
    pub svg: String,
    pub code: String,
    pub host: String,
    pub port: u16,
    pub fingerprint: String,
    pub expires_at: i64,
}

/// Owns the running [`ServerHandle`] (if enabled) and records bind/startup errors.
pub struct MobileServerManager {
    paths: AppPaths,
    lyrics_online: Arc<AtomicBool>,
    handle: Option<ServerHandle>,
    last_error: Option<String>,
}

impl MobileServerManager {
    pub fn new(paths: AppPaths, lyrics_online: Arc<AtomicBool>) -> Self {
        Self {
            paths,
            lyrics_online,
            handle: None,
            last_error: None,
        }
    }

    pub fn is_running(&self) -> bool {
        self.handle.is_some()
    }

    pub fn start(&mut self, setting: &MobileServerSetting) -> Result<(), String> {
        self.stop(sonder_server::DEFAULT_SHUTDOWN_TIMEOUT);
        let server_name = resolved_server_name(setting);
        let config = ServerConfig {
            db_path: self.paths.db.clone(),
            art_dir: self.paths.art.clone(),
            tokens_path: self.paths.mobile_tokens.clone(),
            cert_dir: self.paths.mobile_cert_dir.clone(),
            lyrics_cache_dir: self.paths.lyrics.clone(),
            lyrics_online: self.lyrics_online.clone(),
            port: setting.port,
            server_name,
        };
        match ServerHandle::start(config) {
            Ok(handle) => {
                self.handle = Some(handle);
                self.last_error = None;
                Ok(())
            }
            Err(err) => {
                let msg = err.to_string();
                self.last_error = Some(msg.clone());
                Err(msg)
            }
        }
    }

    pub fn stop(&mut self, timeout: Duration) {
        if let Some(handle) = self.handle.take() {
            handle.stop(timeout);
        }
        self.last_error = None;
    }

    pub fn status(&self, setting: &MobileServerSetting) -> MobileServerStatus {
        let addresses = detect_lan_ipv4_addresses();
        let port = self
            .handle
            .as_ref()
            .map_or(setting.port, ServerHandle::port);
        let primary_url = addresses
            .first()
            .map(|ip| format!("https://{ip}:{port}"));
        let server_name = self
            .handle
            .as_ref()
            .map(|h| h.server_name().to_string())
            .unwrap_or_else(|| resolved_server_name(setting));
        let cert_fingerprint = self
            .handle
            .as_ref()
            .map(|h| h.cert_fingerprint().to_string());
        let devices = self.list_devices();

        MobileServerStatus {
            enabled: setting.enabled,
            running: self.handle.is_some(),
            port,
            server_name,
            addresses,
            primary_url,
            cert_fingerprint,
            devices,
            error: self.last_error.clone(),
        }
    }

    pub fn new_pairing_qr(&self) -> Result<MobilePairingQr, String> {
        let Some(handle) = self.handle.as_ref() else {
            return Err("Mobile streaming server is not running".into());
        };
        let host = detect_lan_ipv4_addresses()
            .into_iter()
            .next()
            .unwrap_or_else(|| "127.0.0.1".to_string());
        let pairing = handle.generate_pairing_code()?;
        let uri = handle.pairing_uri(&host, &pairing.code);
        let svg = render_qr_svg(&uri)?;
        Ok(MobilePairingQr {
            uri,
            svg,
            code: pairing.code,
            host,
            port: handle.port(),
            fingerprint: handle.cert_fingerprint().to_string(),
            expires_at: pairing.expires_at,
        })
    }

    pub fn revoke_device(&self, device_id: &str) -> Result<bool, String> {
        if let Some(handle) = self.handle.as_ref() {
            return handle.revoke_device(device_id).map_err(|e| e.to_string());
        }
        let store = sonder_server::auth::AuthStore::load(&self.paths.mobile_tokens)
            .map_err(|e| e.to_string())?;
        store.revoke_device(device_id).map_err(|e| e.to_string())
    }

    fn list_devices(&self) -> Vec<MobilePairedDevice> {
        if let Some(handle) = self.handle.as_ref() {
            return handle
                .list_devices()
                .into_iter()
                .map(MobilePairedDevice::from)
                .collect();
        }
        sonder_server::auth::AuthStore::load(&self.paths.mobile_tokens)
            .map(|s| {
                s.list_devices()
                    .into_iter()
                    .map(MobilePairedDevice::from)
                    .collect()
            })
            .unwrap_or_default()
    }
}

fn resolved_server_name(setting: &MobileServerSetting) -> String {
    if let Some(name) = setting
        .server_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return name.to_string();
    }
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Sonder Desktop".to_string())
}

fn render_qr_svg(payload: &str) -> Result<String, String> {
    let code = QrCode::new(payload.as_bytes()).map_err(|e| e.to_string())?;
    let xml = code
        .render::<svg::Color>()
        .min_dimensions(200, 200)
        .dark_color(svg::Color("#000000"))
        .light_color(svg::Color("#ffffff"))
        .quiet_zone(true)
        .build();
    Ok(xml)
}

/// Detects non-loopback, non-link-local IPv4 addresses, prioritizing private LAN subnets
/// (`192.168/16`, `10/8`, `172.16/12`), then Tailscale CGNAT (`100.64/10`), then other routable
/// IPv4 interfaces.
pub fn detect_lan_ipv4_addresses() -> Vec<String> {
    let Ok(ifaces) = if_addrs::get_if_addrs() else {
        return Vec::new();
    };
    let mut ranked: Vec<(u8, Ipv4Addr)> = Vec::new();
    for iface in ifaces {
        if iface.is_loopback() {
            continue;
        }
        let std::net::IpAddr::V4(ip) = iface.ip() else {
            continue;
        };
        if ip.is_loopback() || ip.is_link_local() || ip.is_unspecified() || ip.is_broadcast() {
            continue;
        }
        let priority = ipv4_priority(ip);
        if !ranked.iter().any(|(_, existing)| *existing == ip) {
            ranked.push((priority, ip));
        }
    }
    ranked.sort_by_key(|&(prio, ip)| (prio, ip));
    ranked.into_iter().map(|(_, ip)| ip.to_string()).collect()
}

fn ipv4_priority(ip: Ipv4Addr) -> u8 {
    let o = ip.octets();
    if o[0] == 192 && o[1] == 168 {
        0
    } else if o[0] == 10 {
        1
    } else if o[0] == 172 && (16..=31).contains(&o[1]) {
        2
    } else if o[0] == 100 && (64..=127).contains(&o[1]) {
        // Tailscale / CGNAT overlay
        3
    } else {
        4
    }
}

// ----- Tauri Specta commands -----

#[tauri::command]
#[specta::specta]
pub fn mobile_server_status(state: State<'_, AppState>) -> AppResult<MobileServerStatus> {
    let setting = lock(&state.settings).mobile_server.clone();
    Ok(lock(&state.mobile_server).status(&setting))
}

#[tauri::command]
#[specta::specta]
pub fn mobile_server_set_enabled(
    state: State<'_, AppState>,
    enabled: bool,
) -> AppResult<MobileServerStatus> {
    let updated = state.update_settings(|s| {
        s.mobile_server.enabled = enabled;
    })?;
    let mut mgr = lock(&state.mobile_server);
    if enabled {
        let _ = mgr.start(&updated.mobile_server);
    } else {
        mgr.stop(sonder_server::DEFAULT_SHUTDOWN_TIMEOUT);
    }
    Ok(mgr.status(&updated.mobile_server))
}

#[tauri::command]
#[specta::specta]
pub fn mobile_server_set_port(
    state: State<'_, AppState>,
    port: u16,
) -> AppResult<MobileServerStatus> {
    if port < 1024 {
        return Err(AppError("Port must be between 1024 and 65535".into()));
    }
    let updated = state.update_settings(|s| {
        s.mobile_server.port = port;
    })?;
    let mut mgr = lock(&state.mobile_server);
    if updated.mobile_server.enabled {
        let _ = mgr.start(&updated.mobile_server);
    }
    Ok(mgr.status(&updated.mobile_server))
}

#[tauri::command]
#[specta::specta]
pub fn mobile_server_new_pairing_qr(state: State<'_, AppState>) -> AppResult<MobilePairingQr> {
    lock(&state.mobile_server)
        .new_pairing_qr()
        .map_err(AppError)
}

#[tauri::command]
#[specta::specta]
pub fn mobile_server_revoke_device(
    state: State<'_, AppState>,
    device_id: String,
) -> AppResult<MobileServerStatus> {
    let setting = lock(&state.settings).mobile_server.clone();
    let mgr = lock(&state.mobile_server);
    mgr.revoke_device(&device_id).map_err(AppError)?;
    Ok(mgr.status(&setting))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qr_svg_renders_valid_svg() {
        let svg = render_qr_svg(
            "sonder://pair?host=192.168.1.50&port=48210&code=abc123&fp=0123456789abcdef&name=Sonder",
        )
        .unwrap();
        assert!(svg.contains("<svg"));
        assert!(svg.contains("</svg>"));
    }

    #[test]
    fn ipv4_priority_prefers_lan_then_tailscale() {
        assert!(ipv4_priority(Ipv4Addr::new(192, 168, 1, 10)) < ipv4_priority(Ipv4Addr::new(100, 100, 1, 1)));
        assert!(ipv4_priority(Ipv4Addr::new(10, 0, 0, 5)) < ipv4_priority(Ipv4Addr::new(100, 64, 0, 1)));
        assert!(ipv4_priority(Ipv4Addr::new(100, 80, 1, 2)) < ipv4_priority(Ipv4Addr::new(8, 8, 8, 8)));
    }
}
