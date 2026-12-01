//! One-time 256-bit pairing secret, per-IP rate limiting, and SHA-256 hashed bearer tokens.

use std::collections::HashMap;
use std::fs;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::Json;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::AppState;

/// Pairing code validity window.
pub const PAIRING_TTL: Duration = Duration::from_secs(300);
/// Failed pairing attempts before the active code is immediately invalidated.
pub const MAX_PAIRING_FAILURES: u32 = 5;
/// Maximum paired devices allowed at once.
pub const MAX_PAIRED_DEVICES: usize = 20;
/// Maximum `deviceName` length (in Unicode scalar values).
pub const MAX_DEVICE_NAME_CHARS: usize = 64;
/// Maximum request body size for `POST /api/v1/pair`.
pub const PAIR_BODY_LIMIT: usize = 4096;

/// Per-IP rate limit window and max attempts for `POST /api/v1/pair`.
const RATE_LIMIT_WINDOW: Duration = Duration::from_secs(60);
const RATE_LIMIT_MAX_ATTEMPTS: usize = 10;

/// Public view of a paired device (never includes the token hash or raw token).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairedDeviceInfo {
    pub id: String,
    pub name: String,
    pub created_at: i64,
    pub last_used_at: Option<i64>,
}

/// A newly generated one-time pairing secret and its Unix expiry timestamp.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingCode {
    pub code: String,
    pub expires_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredDevice {
    id: String,
    name: String,
    token_sha256: String,
    created_at: i64,
    last_used_at: Option<i64>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct TokenFile {
    devices: Vec<StoredDevice>,
}

struct ActivePairing {
    secret: String,
    expires_at: Instant,
    failed_attempts: u32,
}

struct AuthInner {
    tokens_path: PathBuf,
    devices: Vec<StoredDevice>,
    active_pairing: Option<ActivePairing>,
    ip_attempts: HashMap<IpAddr, Vec<Instant>>,
}

/// Thread-safe pairing & bearer token store.
#[derive(Clone)]
pub struct AuthStore {
    inner: Arc<Mutex<AuthInner>>,
}

impl AuthStore {
    /// Loads paired device digests from `tokens_path` (missing file starts empty).
    pub fn load(tokens_path: impl Into<PathBuf>) -> std::io::Result<Self> {
        let tokens_path = tokens_path.into();
        let devices = if tokens_path.is_file() {
            let raw = fs::read_to_string(&tokens_path)?;
            serde_json::from_str::<TokenFile>(&raw)
                .map(|f| f.devices)
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        Ok(Self {
            inner: Arc::new(Mutex::new(AuthInner {
                tokens_path,
                devices,
                active_pairing: None,
                ip_attempts: HashMap::new(),
            })),
        })
    }

    /// Generates a fresh 256-bit one-time pairing secret valid for [`PAIRING_TTL`].
    pub fn generate_pairing_code(&self) -> Result<PairingCode, String> {
        let secret = random_token_256()?;
        let now = Instant::now();
        let expires_at_unix = unix_now() + PAIRING_TTL.as_secs() as i64;
        let mut inner = self.inner.lock().unwrap();
        inner.active_pairing = Some(ActivePairing {
            secret: secret.clone(),
            expires_at: now + PAIRING_TTL,
            failed_attempts: 0,
        });
        Ok(PairingCode {
            code: secret,
            expires_at: expires_at_unix,
        })
    }

    /// Lists all paired devices (without sensitive hashes).
    pub fn list_devices(&self) -> Vec<PairedDeviceInfo> {
        let inner = self.inner.lock().unwrap();
        inner
            .devices
            .iter()
            .map(|d| PairedDeviceInfo {
                id: d.id.clone(),
                name: d.name.clone(),
                created_at: d.created_at,
                last_used_at: d.last_used_at,
            })
            .collect()
    }

    /// Revokes a paired device by ID and persists immediately. Returns `true` if removed.
    pub fn revoke_device(&self, device_id: &str) -> std::io::Result<bool> {
        let mut inner = self.inner.lock().unwrap();
        let before = inner.devices.len();
        inner.devices.retain(|d| d.id != device_id);
        let removed = inner.devices.len() != before;
        if removed {
            persist_tokens(&inner.tokens_path, &inner.devices)?;
        }
        Ok(removed)
    }

    /// Verifies a raw bearer token in constant time against stored SHA-256 digests.
    pub fn verify_bearer(&self, raw_token: &str) -> Option<String> {
        if raw_token.is_empty() {
            return None;
        }
        let candidate: [u8; 32] = Sha256::digest(raw_token.as_bytes()).into();
        let mut inner = self.inner.lock().unwrap();
        let mut matched_idx = None;
        // Scan every device without early exit to avoid timing side channels.
        for (idx, dev) in inner.devices.iter().enumerate() {
            if let Some(stored) = decode_hex_32(&dev.token_sha256)
                && ct_eq(&candidate, &stored)
            {
                matched_idx = Some(idx);
            }
        }
        if let Some(idx) = matched_idx {
            let now = unix_now();
            inner.devices[idx].last_used_at = Some(now);
            Some(inner.devices[idx].id.clone())
        } else {
            None
        }
    }

    fn attempt_pair(
        &self,
        ip: IpAddr,
        code: &str,
        device_name: &str,
    ) -> Result<(String, String), PairFailure> {
        let name = device_name.trim();
        if name.is_empty() || name.chars().count() > MAX_DEVICE_NAME_CHARS {
            return Err(PairFailure::InvalidDeviceName);
        }

        let mut inner = self.inner.lock().unwrap();
        let now = Instant::now();

        // Per-IP sliding window rate limit.
        let attempts = inner.ip_attempts.entry(ip).or_default();
        attempts.retain(|t| now.duration_since(*t) < RATE_LIMIT_WINDOW);
        if attempts.len() >= RATE_LIMIT_MAX_ATTEMPTS {
            return Err(PairFailure::RateLimited);
        }
        attempts.push(now);

        // Check active pairing secret.
        let Some(active) = inner.active_pairing.as_mut() else {
            return Err(PairFailure::InvalidCode);
        };
        if now >= active.expires_at {
            inner.active_pairing = None;
            return Err(PairFailure::InvalidCode);
        }
        if !ct_eq(active.secret.as_bytes(), code.as_bytes()) {
            active.failed_attempts += 1;
            if active.failed_attempts >= MAX_PAIRING_FAILURES {
                inner.active_pairing = None;
            }
            return Err(PairFailure::InvalidCode);
        }

        if inner.devices.len() >= MAX_PAIRED_DEVICES {
            return Err(PairFailure::MaxDevices);
        }

        // One-time use: invalidate the pairing secret on success.
        inner.active_pairing = None;

        let raw_token = random_token_256().map_err(|_| PairFailure::Internal)?;
        let device_id = random_id_128().map_err(|_| PairFailure::Internal)?;
        let token_sha256 = crate::tls::sha256_hex(raw_token.as_bytes());

        inner.devices.push(StoredDevice {
            id: device_id.clone(),
            name: name.to_string(),
            token_sha256,
            created_at: unix_now(),
            last_used_at: None,
        });
        persist_tokens(&inner.tokens_path, &inner.devices).map_err(|_| PairFailure::Internal)?;

        Ok((device_id, raw_token))
    }
}

/// Builds the QR pairing URI consumed by the Android companion app.
pub fn build_pairing_uri(
    host: &str,
    port: u16,
    code: &str,
    spki_sha256: &str,
    server_name: &str,
) -> String {
    let encoded_name = percent_encode_query(server_name);
    format!(
        "sonder://pair?host={host}&port={port}&code={code}&fp={spki_sha256}&name={encoded_name}"
    )
}

fn percent_encode_query(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            use std::fmt::Write as _;
            let _ = write!(&mut out, "%{b:02X}");
        }
    }
    out
}

enum PairFailure {
    InvalidDeviceName,
    RateLimited,
    InvalidCode,
    MaxDevices,
    Internal,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairRequest {
    pub code: String,
    pub device_name: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairResponse {
    pub device_id: String,
    pub token: String,
    pub server_name: String,
    pub api_version: u32,
}

/// `POST /api/v1/pair`: exchanges a one-time pairing secret for a persistent bearer token.
pub(crate) async fn pair_handler(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Json(req): Json<PairRequest>,
) -> Response {
    match state
        .auth
        .attempt_pair(addr.ip(), &req.code, &req.device_name)
    {
        Ok((device_id, token)) => (
            StatusCode::OK,
            Json(PairResponse {
                device_id,
                token,
                server_name: state.server_name.clone(),
                api_version: crate::API_VERSION,
            }),
        )
            .into_response(),
        Err(PairFailure::InvalidDeviceName) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "code": "invalid_device_name" })),
        )
            .into_response(),
        Err(PairFailure::RateLimited) => (
            StatusCode::TOO_MANY_REQUESTS,
            Json(serde_json::json!({ "code": "rate_limited" })),
        )
            .into_response(),
        Err(PairFailure::InvalidCode) => (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "code": "invalid_pairing_code" })),
        )
            .into_response(),
        Err(PairFailure::MaxDevices) => (
            StatusCode::CONFLICT,
            Json(serde_json::json!({ "code": "max_devices_reached" })),
        )
            .into_response(),
        Err(PairFailure::Internal) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "code": "pairing_failed" })),
        )
            .into_response(),
    }
}

/// Middleware enforcing header-only `Authorization: Bearer <token>` and forbidding query tokens.
pub(crate) async fn require_bearer_auth(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    if has_query_token(req.uri().query()) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "code": "query_token_forbidden" })),
        )
            .into_response();
    }
    let Some(token) = extract_bearer_token(req.headers()) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "code": "unauthorized" })),
        )
            .into_response();
    };
    if state.auth.verify_bearer(token).is_none() {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "code": "unauthorized" })),
        )
            .into_response();
    }
    next.run(req).await
}

fn has_query_token(query: Option<&str>) -> bool {
    let Some(q) = query else {
        return false;
    };
    q.split('&').any(|pair| {
        let key = pair.split('=').next().unwrap_or("");
        key.eq_ignore_ascii_case("token") || key.eq_ignore_ascii_case("access_token")
    })
}

fn extract_bearer_token(headers: &HeaderMap) -> Option<&str> {
    let val = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    val.strip_prefix("Bearer ").map(str::trim)
}

fn random_token_256() -> Result<String, String> {
    let mut buf = [0u8; 32];
    getrandom::fill(&mut buf).map_err(|e| e.to_string())?;
    Ok(URL_SAFE_NO_PAD.encode(buf))
}

fn random_id_128() -> Result<String, String> {
    let mut buf = [0u8; 16];
    getrandom::fill(&mut buf).map_err(|e| e.to_string())?;
    let mut hex = String::with_capacity(32);
    for b in buf {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    Ok(hex)
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn decode_hex_32(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 {
        return None;
    }
    let bytes = hex.as_bytes();
    let mut out = [0u8; 32];
    for i in 0..32 {
        let hi = hex_nibble(bytes[i * 2])?;
        let lo = hex_nibble(bytes[i * 2 + 1])?;
        out[i] = (hi << 4) | lo;
    }
    Some(out)
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn persist_tokens(path: &Path, devices: &[StoredDevice]) -> std::io::Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_vec_pretty(&TokenFile {
        devices: devices.to_vec(),
    })
    .map_err(std::io::Error::other)?;
    let mut tmp_name = path.file_name().unwrap_or_default().to_os_string();
    tmp_name.push(format!(".{}.tmp", std::process::id()));
    let tmp = path.with_file_name(tmp_name);
    fs::write(&tmp, &json)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))?;
    }
    if path.exists() {
        let _ = fs::remove_file(path);
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}
