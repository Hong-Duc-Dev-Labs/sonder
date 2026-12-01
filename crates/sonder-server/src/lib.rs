//! Embedded TLS-authenticated lossless LAN streaming & read-only library server for Sonder.

pub mod auth;
pub mod discovery;
pub mod routes;
pub mod tls;

use std::net::{SocketAddr, TcpListener};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::middleware;
use axum::routing::{get, post};
use sonder_library::{Library, LibraryError};
use tokio_util::sync::CancellationToken;
use tower::limit::ConcurrencyLimitLayer;

pub use auth::{
    MAX_DEVICE_NAME_CHARS, MAX_PAIRED_DEVICES, MAX_PAIRING_FAILURES, PAIR_BODY_LIMIT, PAIRING_TTL,
    PairedDeviceInfo, PairingCode, build_pairing_uri,
};
pub use discovery::MDNS_SERVICE_TYPE;
pub use tls::{TlsError, TlsMaterial};

/// Current HTTP API version.
pub const API_VERSION: u32 = 1;
/// Default HTTPS port for mobile streaming.
pub const DEFAULT_PORT: u16 = 48210;
/// Default bounded shutdown timeout.
pub const DEFAULT_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(1);

const MAX_CONCURRENT_STREAMS: usize = 16;

#[derive(Debug, thiserror::Error)]
pub enum ServerError {
    #[error("failed to open library read-only: {0}")]
    Library(#[from] LibraryError),
    #[error("TLS setup failed: {0}")]
    Tls(#[from] TlsError),
    #[error("auth store I/O failed: {0}")]
    Auth(#[from] std::io::Error),
    #[error("failed to bind TCP listener on port {port}: {source}")]
    Bind { port: u16, source: std::io::Error },
    #[error("failed to spawn server thread: {0}")]
    Thread(std::io::Error),
}

/// Configuration for [`ServerHandle::start`].
#[derive(Clone)]
pub struct ServerConfig {
    pub db_path: PathBuf,
    pub art_dir: PathBuf,
    pub tokens_path: PathBuf,
    pub cert_dir: PathBuf,
    pub lyrics_cache_dir: PathBuf,
    pub lyrics_online: Arc<AtomicBool>,
    pub port: u16,
    pub server_name: String,
}

#[derive(Clone)]
pub(crate) struct AppState {
    pub library: Arc<Mutex<Library>>,
    pub auth: auth::AuthStore,
    pub art_dir: PathBuf,
    pub lyrics_cache_dir: PathBuf,
    pub lyrics_online: Arc<AtomicBool>,
    pub server_name: String,
}

/// Running HTTPS server owning a dedicated Tokio runtime on a named background thread.
pub struct ServerHandle {
    addr: SocketAddr,
    server_name: String,
    cert_fingerprint: String,
    cert_pem: String,
    auth: auth::AuthStore,
    cancel: CancellationToken,
    axum_handle: axum_server::Handle<SocketAddr>,
    mdns: Option<discovery::MdnsGuard>,
    thread: Option<JoinHandle<()>>,
}

impl ServerHandle {
    /// Starts the HTTPS server on a dedicated background thread with its own Tokio runtime.
    ///
    /// Safe to call from any thread (including synchronous desktop startup outside Tokio).
    pub fn start(config: ServerConfig) -> Result<Self, ServerError> {
        let library = Library::open_read_only(&config.db_path, &config.art_dir)?;
        let tls = TlsMaterial::load_or_generate(&config.cert_dir)?;
        let auth = auth::AuthStore::load(&config.tokens_path)?;

        let listener =
            TcpListener::bind(("0.0.0.0", config.port)).map_err(|source| ServerError::Bind {
                port: config.port,
                source,
            })?;
        listener
            .set_nonblocking(true)
            .map_err(|source| ServerError::Bind {
                port: config.port,
                source,
            })?;
        let addr = listener.local_addr().map_err(|source| ServerError::Bind {
            port: config.port,
            source,
        })?;

        let mdns =
            discovery::MdnsGuard::register(&config.server_name, addr.port(), &tls.spki_sha256).ok();

        let state = AppState {
            library: Arc::new(Mutex::new(library)),
            auth: auth.clone(),
            art_dir: config.art_dir,
            lyrics_cache_dir: config.lyrics_cache_dir,
            lyrics_online: config.lyrics_online,
            server_name: config.server_name.clone(),
        };

        let app = build_router(state);
        let cancel = CancellationToken::new();
        let axum_handle = axum_server::Handle::new();

        let thread_cancel = cancel.clone();
        let thread_handle = axum_handle.clone();
        let rustls_config = tls.rustls_config;

        let thread = thread::Builder::new()
            .name("sonder-server".into())
            .spawn(move || {
                let rt = match tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2)
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt,
                    Err(_) => return,
                };

                rt.block_on(async move {
                    let shutdown_handle = thread_handle.clone();
                    let watcher = tokio::spawn(async move {
                        thread_cancel.cancelled().await;
                        shutdown_handle.graceful_shutdown(Some(DEFAULT_SHUTDOWN_TIMEOUT));
                    });

                    match axum_server::from_tcp_rustls(listener, rustls_config) {
                        Ok(server) => {
                            let _ = server
                                .handle(thread_handle)
                                .serve(app.into_make_service_with_connect_info::<SocketAddr>())
                                .await;
                        }
                        Err(e) => {
                            eprintln!("sonder-server failed to start TLS listener: {e}");
                        }
                    }

                    watcher.abort();
                });

                // Bounded drop so lingering blocking tasks cannot stall process exit.
                rt.shutdown_timeout(Duration::from_millis(250));
            })
            .map_err(ServerError::Thread)?;

        Ok(Self {
            addr,
            server_name: config.server_name,
            cert_fingerprint: tls.spki_sha256,
            cert_pem: tls.cert_pem,
            auth,
            cancel,
            axum_handle,
            mdns,
            thread: Some(thread),
        })
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    pub fn port(&self) -> u16 {
        self.addr.port()
    }

    pub fn server_name(&self) -> &str {
        &self.server_name
    }

    /// Lowercase hex SHA-256 of the server certificate's DER SubjectPublicKeyInfo (SPKI).
    pub fn cert_fingerprint(&self) -> &str {
        &self.cert_fingerprint
    }

    /// PEM-encoded self-signed server certificate (useful for TLS tests).
    pub fn cert_pem(&self) -> &str {
        &self.cert_pem
    }

    /// Generates a fresh 256-bit one-time pairing secret (valid for 5 minutes).
    pub fn generate_pairing_code(&self) -> Result<PairingCode, String> {
        self.auth.generate_pairing_code()
    }

    /// Formats the `sonder://pair?...` QR payload for `host` and `code`.
    pub fn pairing_uri(&self, host: &str, code: &str) -> String {
        build_pairing_uri(
            host,
            self.port(),
            code,
            &self.cert_fingerprint,
            &self.server_name,
        )
    }

    /// Lists all paired devices without exposing token hashes.
    pub fn list_devices(&self) -> Vec<PairedDeviceInfo> {
        self.auth.list_devices()
    }

    /// Revokes a paired device by ID immediately.
    pub fn revoke_device(&self, device_id: &str) -> std::io::Result<bool> {
        self.auth.revoke_device(device_id)
    }

    /// Unregisters mDNS immediately, drains active connections within `timeout`, and stops the
    /// background runtime thread.
    pub fn stop(mut self, timeout: Duration) {
        self.stop_inner(timeout);
    }

    fn stop_inner(&mut self, timeout: Duration) {
        if let Some(mut mdns) = self.mdns.take() {
            mdns.unregister();
        }
        self.axum_handle.graceful_shutdown(Some(timeout));
        self.cancel.cancel();

        if let Some(handle) = self.thread.take() {
            let deadline = Instant::now() + timeout + Duration::from_millis(500);
            while !handle.is_finished() && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(10));
            }
            if handle.is_finished() {
                let _ = handle.join();
            }
        }
    }
}

impl Drop for ServerHandle {
    fn drop(&mut self) {
        self.stop_inner(DEFAULT_SHUTDOWN_TIMEOUT);
    }
}

fn build_router(state: AppState) -> Router {
    let pair_route = Router::new()
        .route("/api/v1/pair", post(auth::pair_handler))
        .layer(DefaultBodyLimit::max(auth::PAIR_BODY_LIMIT));

    let stream_route = Router::new()
        .route("/api/v1/stream/{track_id}", get(routes::media::stream))
        .layer(ConcurrencyLimitLayer::new(MAX_CONCURRENT_STREAMS));

    let protected = Router::new()
        .route("/api/v1/health", get(routes::library::health))
        .route("/api/v1/library/home", get(routes::library::home))
        .route("/api/v1/library/albums", get(routes::library::albums))
        .route(
            "/api/v1/library/albums/{id}",
            get(routes::library::album_detail),
        )
        .route("/api/v1/library/artists", get(routes::library::artists))
        .route(
            "/api/v1/library/artists/{id}",
            get(routes::library::artist_detail),
        )
        .route("/api/v1/library/tracks", get(routes::library::tracks))
        .route("/api/v1/library/playlists", get(routes::library::playlists))
        .route(
            "/api/v1/library/playlists/{id}",
            get(routes::library::playlist_detail),
        )
        .route("/api/v1/library/favorites", get(routes::library::favorites))
        .route("/api/v1/library/search", get(routes::library::search))
        .route("/api/v1/art/{hash}", get(routes::media::art))
        .route("/api/v1/lyrics/{track_id}", get(routes::media::lyrics))
        .merge(stream_route)
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            auth::require_bearer_auth,
        ));

    Router::new()
        .merge(pair_route)
        .merge(protected)
        .with_state(state)
}
