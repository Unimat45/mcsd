//! Persistent registry of servers (`<data>/servers.json`).
//!
//! A JSON file rather than SQLite: it holds tens of records, stays
//! human-editable, and keeps the build free of C dependencies so the binary
//! cross-compiles cleanly.

use crate::paths::{Paths, write_atomic};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum ServerKind {
    Vanilla,
    Paper,
    Fabric,
    /// Bring your own jar (Forge, NeoForge, Purpur, ...).
    Custom,
}

impl std::str::FromStr for ServerKind {
    type Err = anyhow::Error;
    fn from_str(s: &str) -> Result<Self> {
        Ok(match s.to_ascii_lowercase().as_str() {
            "vanilla" => Self::Vanilla,
            "paper" => Self::Paper,
            "fabric" => Self::Fabric,
            "custom" => Self::Custom,
            other => bail!("unknown server kind '{other}' (vanilla, paper, fabric, custom)"),
        })
    }
}

impl std::fmt::Display for ServerKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Vanilla => "vanilla",
            Self::Paper => "paper",
            Self::Fabric => "fabric",
            Self::Custom => "custom",
        })
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, utoipa::ToSchema)]
pub struct ServerConfig {
    pub name: String,
    pub kind: ServerKind,
    pub version: String,
    /// Installed build within `version` (Paper build number, Fabric loader
    /// version). None for vanilla/custom, or installs made before mcsd
    /// recorded it.
    #[serde(default)]
    #[schema(required = true)]
    pub build: Option<String>,
    pub memory_mb: u32,
    pub port: u16,
    /// Java feature version the server needs (resolved at install time).
    #[serde(default)]
    #[schema(required = true)]
    pub java_major: Option<u32>,
    /// Explicit java binary; overrides automatic runtime selection.
    #[serde(default)]
    #[schema(required = true)]
    pub java_path: Option<String>,
    /// Run on exactly this Java feature version instead of the one the
    /// Minecraft version asks for (downloaded if missing). `java_path` wins
    /// over it. Unlike `java_major`, it survives reinstalls.
    #[serde(default)]
    #[schema(required = true)]
    pub java_override: Option<u32>,
    #[serde(default)]
    #[schema(required = true)]
    pub jvm_args: Vec<String>,
    #[serde(default = "default_jar")]
    #[schema(required = true)]
    pub jar: String,
    /// Start when the daemon starts.
    #[serde(default)]
    #[schema(required = true)]
    pub autostart: bool,
    /// Restart (with backoff) when the process crashes.
    #[serde(default = "yes")]
    #[schema(required = true)]
    pub auto_restart: bool,
    /// Seconds to wait after sending `stop` before killing the process.
    #[serde(default = "default_stop_timeout")]
    #[schema(required = true)]
    pub stop_timeout_secs: u64,
    /// Extra hostnames the proxy routes to this server, on top of
    /// `<name>.<domain>`.
    #[serde(default)]
    #[schema(required = true)]
    pub hostnames: Vec<String>,
    /// The proxy starts each connection with a PROXY protocol header so the
    /// server sees players' real IPs. mcsd turns it on in Paper's config;
    /// other servers need it set up by hand (Fabric: a mod).
    #[serde(default)]
    #[schema(required = true)]
    pub proxy_protocol: bool,
    #[serde(default)]
    #[schema(required = true)]
    pub installed: bool,
    /// Was running when the daemon last shut down -> restarted on boot.
    #[serde(default)]
    #[schema(required = true)]
    pub was_running: bool,
    /// PID of the last process, used to clean up orphans after a daemon crash.
    #[serde(default)]
    #[schema(required = true)]
    pub last_pid: Option<u32>,
    pub created_at: i64,
}

pub fn default_jar() -> String {
    "server.jar".into()
}
fn yes() -> bool {
    true
}
pub fn default_stop_timeout() -> u64 {
    60
}

pub fn load(paths: &Paths) -> Result<Vec<ServerConfig>> {
    let file = paths.registry_file();
    if !file.exists() {
        return Ok(vec![]);
    }
    let text = std::fs::read_to_string(&file).with_context(|| format!("reading {}", file.display()))?;
    serde_json::from_str(&text).with_context(|| format!("parsing {}", file.display()))
}

pub fn save(paths: &Paths, servers: &[ServerConfig]) -> Result<()> {
    write_atomic(&paths.registry_file(), &serde_json::to_vec_pretty(servers)?)
}

/// Names double as directory names, so keep them portable.
pub fn validate_name(name: &str) -> Result<()> {
    let ok_chars = name
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
    if name.is_empty() || name.len() > 32 || !ok_chars || name.starts_with(['-', '_']) {
        bail!("invalid name '{name}': use 1-32 chars of a-z, 0-9, '-' or '_'");
    }
    const RESERVED: &[&str] = &[
        "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
        "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
    ];
    if RESERVED.contains(&name) {
        bail!("'{name}' is a reserved file name on Windows");
    }
    Ok(())
}

/// Clean up hostnames typed by a user: lowercase, no trailing dot, no
/// duplicates, empty entries dropped.
pub fn normalize_hostnames(list: Vec<String>) -> Result<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for h in list {
        let h = h.trim().trim_end_matches('.').to_ascii_lowercase();
        if h.is_empty() {
            continue;
        }
        let ok = h.len() <= 253
            && h.split('.').all(|label| {
                !label.is_empty()
                    && label.len() <= 63
                    && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            });
        if !ok {
            bail!("invalid hostname '{h}'");
        }
        if !out.contains(&h) {
            out.push(h);
        }
    }
    Ok(out)
}
