//! Self-signed ECDSA P-256 TLS certificate persistence and SPKI SHA-256 fingerprint.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum_server::tls_rustls::RustlsConfig;
use rcgen::{CertificateParams, DistinguishedName, DnType, KeyPair, PKCS_ECDSA_P256_SHA256};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use sha2::{Digest, Sha256};

const CERT_FILE: &str = "cert.pem";
const KEY_FILE: &str = "key.pem";

#[derive(Debug, thiserror::Error)]
pub enum TlsError {
    #[error("TLS I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("certificate generation error: {0}")]
    CertGen(#[from] rcgen::Error),
    #[error("PEM parse error: {0}")]
    Pem(String),
    #[error("rustls configuration error: {0}")]
    Rustls(#[from] rustls::Error),
}

/// Loaded TLS configuration and certificate fingerprint for QR pinning.
#[derive(Clone)]
pub struct TlsMaterial {
    pub rustls_config: RustlsConfig,
    /// Lowercase hex SHA-256 of the certificate's DER SubjectPublicKeyInfo (SPKI).
    pub spki_sha256: String,
    pub cert_pem: String,
}

impl TlsMaterial {
    /// Loads `cert.pem` and `key.pem` from `cert_dir`, or generates and persists a fresh
    /// self-signed ECDSA P-256 pair when absent or unreadable.
    pub fn load_or_generate(cert_dir: &Path) -> Result<Self, TlsError> {
        fs::create_dir_all(cert_dir)?;
        let cert_path = cert_dir.join(CERT_FILE);
        let key_path = cert_dir.join(KEY_FILE);

        if cert_path.is_file()
            && key_path.is_file()
            && let Ok(material) = Self::load_existing(&cert_path, &key_path)
        {
            return Ok(material);
        }

        let key_pair = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256)?;
        let mut params = CertificateParams::new(vec![
            "localhost".to_string(),
            "127.0.0.1".to_string(),
            "::1".to_string(),
        ])?;
        let mut dn = DistinguishedName::new();
        dn.push(DnType::CommonName, "Sonder Local Server");
        params.distinguished_name = dn;

        let cert = params.self_signed(&key_pair)?;
        let cert_pem = cert.pem();
        let key_pem = key_pair.serialize_pem();

        write_file_atomic(&cert_path, cert_pem.as_bytes(), false)?;
        write_file_atomic(&key_path, key_pem.as_bytes(), true)?;

        Self::from_pem(&cert_pem, &key_pem, &key_pair)
    }

    fn load_existing(cert_path: &Path, key_path: &Path) -> Result<Self, TlsError> {
        let cert_pem = fs::read_to_string(cert_path)?;
        let key_pem = fs::read_to_string(key_path)?;
        let key_pair = KeyPair::from_pem(&key_pem)?;
        Self::from_pem(&cert_pem, &key_pem, &key_pair)
    }

    fn from_pem(cert_pem: &str, key_pem: &str, key_pair: &KeyPair) -> Result<Self, TlsError> {
        let spki_der = key_pair.public_key_der();
        let spki_sha256 = sha256_hex(&spki_der);

        let certs: Vec<CertificateDer<'static>> =
            CertificateDer::pem_slice_iter(cert_pem.as_bytes())
                .collect::<Result<_, _>>()
                .map_err(|e| TlsError::Pem(e.to_string()))?;
        if certs.is_empty() {
            return Err(TlsError::Pem("no certificates in cert.pem".into()));
        }
        let key = PrivateKeyDer::from_pem_slice(key_pem.as_bytes())
            .map_err(|e| TlsError::Pem(e.to_string()))?;

        let mut server_config = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(certs, key)?;
        server_config.alpn_protocols = vec![b"http/1.1".to_vec()];

        Ok(Self {
            rustls_config: RustlsConfig::from_config(Arc::new(server_config)),
            spki_sha256,
            cert_pem: cert_pem.to_string(),
        })
    }
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

fn write_file_atomic(path: &Path, bytes: &[u8], secret: bool) -> std::io::Result<()> {
    let tmp = tmp_path(path);
    fs::write(&tmp, bytes)?;
    #[cfg(unix)]
    if secret {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(not(unix))]
    let _ = secret;
    // On Windows fs::rename fails if destination exists; remove first when replacing.
    if path.exists() {
        let _ = fs::remove_file(path);
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

fn tmp_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.tmp", std::process::id()));
    path.with_file_name(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_persists_and_reloads_same_spki_fingerprint() {
        let dir = tempfile::tempdir().unwrap();
        let first = TlsMaterial::load_or_generate(dir.path()).unwrap();
        assert_eq!(first.spki_sha256.len(), 64);
        assert!(
            first
                .spki_sha256
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        );
        let second = TlsMaterial::load_or_generate(dir.path()).unwrap();
        assert_eq!(first.spki_sha256, second.spki_sha256);
        assert_eq!(first.cert_pem, second.cert_pem);
    }
}
