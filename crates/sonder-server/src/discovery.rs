//! mDNS service advertisement (`_sonder._tcp.local.`) with clean unregistration on shutdown.

use std::time::Duration;

use mdns_sd::{ServiceDaemon, ServiceInfo};

pub const MDNS_SERVICE_TYPE: &str = "_sonder._tcp.local.";

const SHUTDOWN_WAIT: Duration = Duration::from_millis(250);

/// Active mDNS registration that unregisters cleanly on [`unregister`](Self::unregister) or drop.
pub struct MdnsGuard {
    daemon: Option<ServiceDaemon>,
    fullname: String,
}

impl MdnsGuard {
    /// Advertises this Sonder server on the local network.
    pub fn register(
        server_name: &str,
        port: u16,
        spki_sha256: &str,
    ) -> Result<Self, mdns_sd::Error> {
        let daemon = ServiceDaemon::new()?;
        let instance = sanitize_instance_name(server_name);
        let host_name = format!("{}.local.", sanitize_hostname(&instance));
        let fp_prefix = spki_sha256.get(..16).unwrap_or(spki_sha256);
        let ver = crate::API_VERSION.to_string();
        let props = [
            ("ver", ver.as_str()),
            ("fp", fp_prefix),
            ("name", server_name),
        ];

        let info = ServiceInfo::new(
            MDNS_SERVICE_TYPE,
            &instance,
            &host_name,
            "",
            port,
            &props[..],
        )?
        .enable_addr_auto();

        let fullname = info.get_fullname().to_string();
        daemon.register(info)?;

        Ok(Self {
            daemon: Some(daemon),
            fullname,
        })
    }

    /// Sends mDNS goodbye packets and shuts down the daemon within a bounded timeout.
    pub fn unregister(&mut self) {
        if let Some(daemon) = self.daemon.take() {
            if let Ok(rx) = daemon.unregister(&self.fullname) {
                let _ = rx.recv_timeout(SHUTDOWN_WAIT);
            }
            if let Ok(rx) = daemon.shutdown() {
                let _ = rx.recv_timeout(SHUTDOWN_WAIT);
            }
        }
    }
}

impl Drop for MdnsGuard {
    fn drop(&mut self) {
        self.unregister();
    }
}

fn sanitize_instance_name(name: &str) -> String {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        "Sonder".to_string()
    } else {
        trimmed.chars().take(63).collect()
    }
}

fn sanitize_hostname(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('-');
    if trimmed.is_empty() {
        "sonder".to_string()
    } else {
        trimmed.chars().take(48).collect()
    }
}
