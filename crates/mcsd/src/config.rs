use crate::paths::{Paths, write_atomic};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

pub const DEFAULT_BIND: &str = "127.0.0.1:8765";

/// Daemon settings, stored in `<data>/config.toml`.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct DaemonConfig {
    /// Address the HTTP API + dashboard listen on. Keep it on loopback unless
    /// you put a TLS reverse proxy in front of it.
    #[serde(default = "default_bind")]
    pub bind: String,
    /// Bearer token required by every API call (CLI and dashboard).
    pub token: String,
    /// Minecraft proxy: one public port, players routed by hostname.
    #[serde(default)]
    pub proxy: ProxyConfig,
}

/// `[proxy]` in config.toml. Read once at daemon start.
#[derive(Serialize, Deserialize, Clone, Debug, utoipa::ToSchema)]
#[serde(default)]
pub struct ProxyConfig {
    /// Listen for players on `bind` and route each connection to a server by
    /// the hostname the player typed. Servers keep their own ports internally.
    pub enabled: bool,
    pub bind: String,
    /// With a domain, `<server>.<domain>` routes to `<server>`. Empty: the
    /// first label of any hostname is used (`survival.10.0.0.5.nip.io`).
    pub domain: String,
    /// Server for hostnames that match nothing (e.g. a bare IP). Empty: the
    /// only server, if there is exactly one.
    pub default_server: String,
}

pub const DEFAULT_PROXY_BIND: &str = "0.0.0.0:25565";

impl Default for ProxyConfig {
    /// Configs written before the proxy existed keep working unchanged.
    fn default() -> Self {
        Self {
            enabled: false,
            bind: DEFAULT_PROXY_BIND.into(),
            domain: String::new(),
            default_server: String::new(),
        }
    }
}

impl ProxyConfig {
    /// Port the proxy listens on, which servers must not use.
    pub fn port(&self) -> Option<u16> {
        self.bind.rsplit_once(':').and_then(|(_, p)| p.parse().ok())
    }

    /// Lowercased, without surrounding dots.
    pub fn domain(&self) -> String {
        self.domain.trim().trim_matches('.').to_ascii_lowercase()
    }
}

fn default_bind() -> String {
    DEFAULT_BIND.to_string()
}

impl DaemonConfig {
    pub fn load_or_init(paths: &Paths) -> Result<Self> {
        let file = paths.config_file();
        if file.exists() {
            let text = std::fs::read_to_string(&file)
                .with_context(|| format!("reading {}", file.display()))?;
            return toml::from_str(&text).with_context(|| format!("parsing {}", file.display()));
        }
        std::fs::create_dir_all(&paths.root)?;
        let cfg = DaemonConfig {
            bind: default_bind(),
            token: random_token(),
            // New installs get the proxy; upgraded ones opt in.
            proxy: ProxyConfig { enabled: true, ..Default::default() },
        };
        cfg.save(paths)?;
        Ok(cfg)
    }

    /// Write the whole file (comments other than the header are not kept).
    pub fn save(&self, paths: &Paths) -> Result<()> {
        let file = paths.config_file();
        let body = format!("{HEADER}{}", toml::to_string_pretty(self)?);
        write_atomic(&file, body.as_bytes())?;
        restrict_permissions(&file);
        Ok(())
    }

    /// Where the API listens: `MCSD_BIND` if set (Docker sets it), else
    /// `bind`. The variable is never written to config.toml.
    pub fn effective_bind(&self) -> String {
        match std::env::var("MCSD_BIND") {
            Ok(b) if !b.trim().is_empty() => b.trim().to_string(),
            _ => self.bind.clone(),
        }
    }

    /// URL a local client should use to reach the daemon.
    pub fn local_url(&self) -> String {
        let bind = self.effective_bind().replace("0.0.0.0", "127.0.0.1").replace("[::]", "[::1]");
        format!("http://{bind}")
    }
}

const HEADER: &str = "\
# mcsd daemon configuration (restart the daemon after editing by hand)
# bind: address of the API/dashboard. Exposing it beyond 127.0.0.1 gives
#       remote console access to anyone holding the token; use a TLS proxy.
# [proxy]: players join every server through one port, routed by hostname:
#       <server>.<domain>, or the first part of any hostname when domain = \"\".
#       default_server gets everything else (\"\" = the only server, if just one).
#       Also editable in the dashboard (Settings), which applies it right away.
";

fn random_token() -> String {
    let bytes: [u8; 24] = rand::random();
    hex::encode(bytes)
}

#[cfg(unix)]
fn restrict_permissions(file: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o600));
}
#[cfg(not(unix))]
fn restrict_permissions(_file: &std::path::Path) {
    // %APPDATA% is already per-user on Windows.
}
