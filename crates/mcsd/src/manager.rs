//! Owns all instances: registry persistence, creation/removal, boot and
//! graceful shutdown, resource sampling.

use crate::config::ProxyConfig;
use crate::instance::{Ctx, Instance, Status};
use crate::paths::Paths;
use crate::procutil;
use crate::properties::{self, Properties, Property};
use crate::registry::{self, ServerConfig, ServerKind};
use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;
use tokio::sync::mpsc;

pub const DEFAULT_PORT: u16 = 25565;
pub const DEFAULT_MEMORY_MB: u32 = 2048;

#[derive(Deserialize, Debug, Default, utoipa::ToSchema)]
pub struct CreateRequest {
    pub name: String,
    pub kind: Option<ServerKind>,
    /// Defaults to the latest release for the kind.
    pub version: Option<String>,
    pub memory_mb: Option<u32>,
    pub port: Option<u16>,
    #[serde(default)]
    pub accept_eula: bool,
    #[serde(default)]
    pub autostart: bool,
    /// Start the server as soon as the install finishes.
    #[serde(default)]
    pub start: bool,
    pub java_major: Option<u32>,
    pub java_path: Option<String>,
    /// Force this Java feature version (see `ServerConfig::java_override`).
    pub java_override: Option<u32>,
    #[serde(default)]
    pub jvm_args: Vec<String>,
    /// Custom servers: path (on the daemon's machine) of a jar to copy in.
    pub jar_source: Option<String>,
    /// Extra hostnames the proxy routes to this server.
    #[serde(default)]
    pub hostnames: Vec<String>,
    /// Defaults to on for Paper, off otherwise.
    pub proxy_protocol: Option<bool>,
}

#[derive(Deserialize, Debug, Default, utoipa::ToSchema)]
pub struct UpdateRequest {
    pub version: Option<String>,
    pub memory_mb: Option<u32>,
    pub port: Option<u16>,
    pub autostart: Option<bool>,
    pub auto_restart: Option<bool>,
    pub stop_timeout_secs: Option<u64>,
    pub jvm_args: Option<Vec<String>>,
    /// Empty string clears the override.
    pub java_path: Option<String>,
    pub java_major: Option<u32>,
    /// Force this Java feature version; 0 goes back to automatic.
    pub java_override: Option<u32>,
    /// Replaces the list; empty clears it.
    pub hostnames: Option<Vec<String>>,
    pub proxy_protocol: Option<bool>,
}

/// Newer jars available for a server.
#[derive(Serialize, Debug, utoipa::ToSchema)]
pub struct UpdateInfo {
    /// Installed Minecraft version.
    pub version: String,
    /// Installed build (Paper build number, Fabric loader version); null when
    /// unknown or not applicable (vanilla).
    #[schema(required = true)]
    pub build: Option<String>,
    /// Newest build of the installed Minecraft version.
    #[schema(required = true)]
    pub latest_build: Option<String>,
    /// A different build of the installed version is available.
    pub build_update: bool,
    /// Minecraft versions newer than the installed one, newest first.
    pub newer_versions: Vec<String>,
    /// false for custom servers: mcsd can't update their jar.
    pub supported: bool,
}

/// How to change a server.properties file.
pub enum PropertiesEdit {
    /// Change/add some keys and remove others; everything else is preserved.
    Patch { set: BTreeMap<String, String>, remove: Vec<String> },
    /// Replace the whole file.
    Raw(String),
}

#[derive(Serialize, Debug, utoipa::ToSchema)]
pub struct PropertiesView {
    /// The file exists on disk.
    pub exists: bool,
    /// Minecraft has written the full file (i.e. the server started at least
    /// once), so the keys present are exactly the ones this version supports.
    pub generated: bool,
    pub entries: Vec<Property>,
    pub raw: String,
    /// The server is running: changes apply on the next restart.
    pub restart_required: bool,
}

pub struct Manager {
    pub ctx: Arc<Ctx>,
    instances: RwLock<BTreeMap<String, Arc<Instance>>>,
    save_lock: Mutex<()>,
    /// Serialises read-modify-write cycles on server.properties files.
    props_lock: tokio::sync::Mutex<()>,
}

impl Manager {
    pub async fn load(paths: Paths, http: reqwest::Client, proxy: ProxyConfig) -> Result<Arc<Self>> {
        let (persist_tx, mut persist_rx) = mpsc::unbounded_channel();
        let ctx = Arc::new(Ctx::new(paths, http, proxy, persist_tx));
        let mut map = BTreeMap::new();
        for cfg in registry::load(&ctx.paths)? {
            map.insert(cfg.name.clone(), Instance::new(ctx.clone(), cfg));
        }
        let mgr = Arc::new(Self {
            ctx,
            instances: RwLock::new(map),
            save_lock: Mutex::new(()),
            props_lock: tokio::sync::Mutex::new(()),
        });

        // Debounced registry writer.
        let weak = Arc::downgrade(&mgr);
        tokio::spawn(async move {
            while persist_rx.recv().await.is_some() {
                tokio::time::sleep(Duration::from_millis(200)).await;
                while persist_rx.try_recv().is_ok() {}
                let Some(m) = weak.upgrade() else { break };
                if let Err(e) = m.persist() {
                    tracing::error!("saving registry: {e:#}");
                }
            }
        });
        Ok(mgr)
    }

    pub fn persist(&self) -> Result<()> {
        let _g = self.save_lock.lock().unwrap();
        let cfgs: Vec<ServerConfig> = self.list().iter().map(|i| i.config()).collect();
        registry::save(&self.ctx.paths, &cfgs)
    }

    pub fn list(&self) -> Vec<Arc<Instance>> {
        self.instances.read().unwrap().values().cloned().collect()
    }

    pub fn get(&self, name: &str) -> Option<Arc<Instance>> {
        self.instances.read().unwrap().get(name).cloned()
    }

    /// Clean up after a previous crash, then start servers that were running
    /// at shutdown (or are marked autostart).
    pub async fn boot(self: &Arc<Self>) {
        self.move_off_proxy_port().await;
        for inst in self.list() {
            let cfg = inst.config();
            if let Some(pid) = cfg.last_pid {
                procutil::reap_orphan(pid, &inst.dir()).await;
                inst.update_config(|c| c.last_pid = None);
            }
            if cfg.was_running || cfg.autostart {
                tracing::info!(server = %inst.name, "starting on boot");
                if let Err(e) = inst.start().await {
                    tracing::error!(server = %inst.name, "boot start failed: {e:#}");
                }
            }
        }
    }

    /// Stop every server gracefully (in parallel), remembering which ones
    /// were running so the next boot restarts them.
    pub async fn shutdown(&self) {
        let running: Vec<_> = self
            .list()
            .into_iter()
            .filter(|i| i.status().is_active() || i.status() == Status::Crashed)
            .collect();
        if !running.is_empty() {
            tracing::info!("stopping {} server(s)...", running.len());
        }
        futures_util::future::join_all(running.iter().map(|i| i.stop_for_shutdown())).await;
        if let Err(e) = self.persist() {
            tracing::error!("saving registry: {e:#}");
        }
    }

    pub async fn create(self: &Arc<Self>, req: CreateRequest) -> Result<Arc<Instance>> {
        registry::validate_name(&req.name)?;
        if self.get(&req.name).is_some() {
            bail!("a server named '{}' already exists", req.name);
        }
        if !req.accept_eula {
            bail!("you must accept the Minecraft EULA (https://aka.ms/MinecraftEULA)");
        }
        let kind = req.kind.unwrap_or(ServerKind::Paper);
        let version = match req.version.as_deref().map(str::trim) {
            Some(v) if !v.is_empty() => v.to_string(),
            _ if kind == ServerKind::Custom => "custom".into(),
            _ => self
                .ctx
                .providers
                .versions(kind)
                .await?
                .into_iter()
                .next()
                .context("no versions available")?,
        };
        if kind != ServerKind::Custom {
            // Fail fast on typos instead of erroring later in the background install.
            self.ctx.providers.resolve(kind, &version).await?;
        }
        let jar_source = req.jar_source.filter(|s| !s.trim().is_empty()).map(PathBuf::from);
        if let Some(src) = &jar_source
            && !src.is_file()
        {
            bail!("jar not found: {}", src.display());
        }
        let port = match req.port {
            Some(p) => p,
            None => self.free_port(),
        };
        self.check_port(port, &req.name)?;
        let memory_mb = req.memory_mb.unwrap_or(DEFAULT_MEMORY_MB);
        if memory_mb < 256 {
            bail!("memory must be at least 256 MB");
        }
        let hostnames = self.check_hostnames(req.hostnames, &req.name)?;
        let proxy_protocol = req.proxy_protocol.unwrap_or(kind == ServerKind::Paper);
        check_proxy_protocol(kind, proxy_protocol)?;

        let cfg = ServerConfig {
            name: req.name.clone(),
            kind,
            version,
            build: None,
            memory_mb,
            port,
            java_major: req.java_major,
            java_path: req.java_path.filter(|s| !s.trim().is_empty()),
            java_override: req.java_override.filter(|&m| m > 0),
            jvm_args: req.jvm_args,
            jar: registry::default_jar(),
            autostart: req.autostart,
            auto_restart: true,
            stop_timeout_secs: registry::default_stop_timeout(),
            hostnames,
            proxy_protocol,
            installed: false,
            was_running: false,
            last_pid: None,
            created_at: chrono::Utc::now().timestamp_millis(),
        };
        let inst = {
            let mut map = self.instances.write().unwrap();
            if map.contains_key(&cfg.name) {
                bail!("a server named '{}' already exists", cfg.name);
            }
            let inst = Instance::new(self.ctx.clone(), cfg);
            map.insert(inst.name.clone(), inst.clone());
            inst
        };
        self.persist()?;
        inst.sys(format!("Server '{}' created.", inst.name));

        let bg = inst.clone();
        let start = req.start;
        tokio::spawn(async move {
            if bg.install(jar_source).await.is_ok() && start {
                let _ = bg.start().await;
            }
        });
        Ok(inst)
    }

    pub async fn update(&self, name: &str, req: UpdateRequest) -> Result<Arc<Instance>> {
        let inst = self.get(name).context("no such server")?;
        let cfg = inst.config();
        let stopped = matches!(inst.status(), Status::Stopped | Status::Error | Status::Crashed);
        if let Some(m) = req.memory_mb
            && m < 256
        {
            bail!("memory must be at least 256 MB");
        }
        if let Some(port) = req.port {
            self.check_port(port, name)?;
        }
        let hostnames = req.hostnames.map(|h| self.check_hostnames(h, name)).transpose()?;
        if let Some(on) = req.proxy_protocol {
            check_proxy_protocol(cfg.kind, on)?;
        }
        if let Some(m) = req.java_override
            && m > 0
            && cfg.kind != ServerKind::Custom
            && let Some(needed) = cfg.java_major
        {
            crate::java::check_override(m, needed)?;
        }
        let version_changed = req.version.as_ref().is_some_and(|v| *v != cfg.version);
        if version_changed {
            if !stopped {
                bail!("stop the server before changing its version");
            }
            if cfg.kind != ServerKind::Custom {
                self.ctx.providers.resolve(cfg.kind, req.version.as_deref().unwrap()).await?;
            }
        }
        if let Some(port) = req.port
            && inst.dir().exists()
        {
            let _g = self.props_lock.lock().await;
            properties::set_in_file(&inst.dir().join(properties::FILE_NAME), "server-port", &port.to_string())?;
        }
        inst.update_config(|c| {
            if let Some(v) = req.version {
                if version_changed {
                    c.installed = false; // re-download on next start
                    if c.kind != ServerKind::Custom {
                        c.java_major = None;
                    }
                }
                c.version = v;
            }
            if let Some(v) = req.memory_mb {
                c.memory_mb = v;
            }
            if let Some(v) = req.port {
                c.port = v;
            }
            if let Some(v) = req.autostart {
                c.autostart = v;
            }
            if let Some(v) = req.auto_restart {
                c.auto_restart = v;
            }
            if let Some(v) = req.stop_timeout_secs {
                c.stop_timeout_secs = v.max(5);
            }
            if let Some(v) = req.jvm_args {
                c.jvm_args = v.into_iter().filter(|a| !a.trim().is_empty()).collect();
            }
            if let Some(v) = req.java_path {
                c.java_path = Some(v).filter(|s| !s.trim().is_empty());
            }
            if let Some(v) = req.java_major {
                c.java_major = Some(v);
            }
            if let Some(v) = req.java_override {
                c.java_override = Some(v).filter(|&m| m > 0);
            }
            if let Some(v) = hostnames {
                c.hostnames = v;
            }
            if let Some(v) = req.proxy_protocol {
                c.proxy_protocol = v;
            }
        });
        if !stopped {
            inst.sys("Settings saved; they apply on the next restart.");
        }
        Ok(inst)
    }

    pub fn properties(&self, name: &str) -> Result<PropertiesView> {
        let inst = self.get(name).context("no such server")?;
        let path = inst.dir().join(properties::FILE_NAME);
        let raw = match std::fs::read(&path) {
            Ok(bytes) => Some(properties::decode(&bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
        };
        let entries = raw.as_deref().map(Properties::parse).unwrap_or_default().entries();
        Ok(PropertiesView {
            exists: raw.is_some(),
            generated: raw
                .as_deref()
                .is_some_and(|r| r.trim_start().starts_with("#Minecraft server properties")),
            entries,
            raw: raw.unwrap_or_default(),
            restart_required: inst.status().is_active(),
        })
    }

    /// Edit server.properties. `server-port` stays in sync with the port mcsd
    /// tracks (conflicts with other servers are rejected).
    pub async fn edit_properties(&self, name: &str, edit: PropertiesEdit) -> Result<PropertiesView> {
        let _g = self.props_lock.lock().await;
        let inst = self.get(name).context("no such server")?;
        if inst.status() == Status::Installing {
            bail!("wait for the install to finish");
        }
        let path = inst.dir().join(properties::FILE_NAME);
        let mut props = match edit {
            PropertiesEdit::Raw(text) => Properties::parse(&properties::ascii_escape_raw(&text)),
            PropertiesEdit::Patch { set, remove } => {
                let mut p = Properties::load(&path)?.unwrap_or_default();
                for key in &remove {
                    p.remove(key);
                }
                for (key, value) in &set {
                    p.set(key, value)?;
                }
                p
            }
        };
        for entry in props.entries() {
            properties::validate_key(&entry.key)?;
        }

        let current = inst.config().port;
        let port = match props.get("server-port") {
            None => {
                // mcsd needs to know the port: never let it fall back to 25565 silently.
                props.set("server-port", &current.to_string())?;
                current
            }
            Some(v) => v
                .trim()
                .parse::<u16>()
                .map_err(|_| anyhow!("server-port must be a number between 1024 and 65535"))?,
        };
        if port != current {
            self.check_port(port, name)?;
        }
        props.save(&path)?;
        if port != current {
            inst.update_config(|c| c.port = port);
        }
        inst.sys(if inst.status().is_active() {
            "server.properties updated; restart the server to apply."
        } else {
            "server.properties updated."
        });
        self.properties(name)
    }

    pub async fn remove(&self, name: &str, delete_files: bool) -> Result<()> {
        let inst = self.get(name).context("no such server")?;
        let status = inst.status();
        if status.is_active() || status == Status::Installing {
            bail!("server '{name}' is {status}; stop it first");
        }
        let _ = inst.stop().await; // cancels a pending crash-restart
        self.instances.write().unwrap().remove(name);
        self.persist()?;
        if delete_files {
            let dirs = [self.ctx.paths.server_dir(name), self.ctx.paths.console_log_dir(name)];
            tokio::task::spawn_blocking(move || {
                for d in dirs {
                    if d.exists() {
                        std::fs::remove_dir_all(&d).with_context(|| format!("deleting {}", d.display()))?;
                    }
                }
                anyhow::Ok(())
            })
            .await??;
        }
        Ok(())
    }

    /// The port the Minecraft proxy listens on, when it is enabled.
    fn proxy_port(&self) -> Option<u16> {
        self.ctx.proxy().as_ref().and_then(ProxyConfig::port)
    }

    fn free_port(&self) -> u16 {
        let mut used: Vec<u16> = self.list().iter().map(|i| i.config().port).collect();
        used.extend(self.proxy_port());
        (DEFAULT_PORT..u16::MAX).find(|p| !used.contains(p)).unwrap_or(DEFAULT_PORT)
    }

    fn check_port(&self, port: u16, owner: &str) -> Result<()> {
        if port < 1024 {
            bail!("port {port} is privileged; use 1024-65535");
        }
        if self.proxy_port() == Some(port) {
            bail!("port {port} is the mcsd proxy's port; players join through it, so give the server another one");
        }
        if let Some(other) = self.list().iter().find(|i| i.name != owner && i.config().port == port) {
            bail!("port {port} is already used by server '{}'", other.name);
        }
        Ok(())
    }

    /// Validate and normalise hostnames; each may belong to one server only.
    fn check_hostnames(&self, list: Vec<String>, owner: &str) -> Result<Vec<String>> {
        let list = registry::normalize_hostnames(list)?;
        for inst in self.list() {
            if inst.name == owner {
                continue;
            }
            if let Some(h) = inst.config().hostnames.iter().find(|h| list.contains(h)) {
                bail!("hostname '{h}' is already used by server '{}'", inst.name);
            }
        }
        Ok(list)
    }

    /// Enabling the proxy on an existing install: a stopped server sitting on
    /// its port (usually 25565) moves to a free one.
    pub async fn move_off_proxy_port(&self) {
        let Some(proxy_port) = self.proxy_port() else { return };
        for inst in self.list() {
            if inst.config().port != proxy_port || inst.status().is_active() {
                continue;
            }
            let port = self.free_port();
            if inst.dir().exists() {
                let _g = self.props_lock.lock().await;
                let file = inst.dir().join(properties::FILE_NAME);
                if let Err(e) = properties::set_in_file(&file, "server-port", &port.to_string()) {
                    tracing::error!(server = %inst.name, "cannot move off the proxy port: {e:#}");
                    continue;
                }
            }
            inst.update_config(|c| c.port = port);
            let msg = format!("Moved to port {port}: the mcsd proxy now listens on {proxy_port} and routes players here.");
            tracing::warn!(server = %inst.name, "{msg}");
            inst.sys(msg);
        }
    }

    pub fn players(&self, name: &str) -> Result<crate::players::PlayersView> {
        let inst = self.get(name).context("no such server")?;
        crate::players::view(&inst)
    }

    pub async fn player_action(&self, name: &str, action: crate::players::PlayerAction) -> Result<crate::players::PlayersView> {
        let inst = self.get(name).context("no such server")?;
        crate::players::apply(&inst, &self.ctx.http, &self.props_lock, action).await?;
        crate::players::view(&inst)
    }

    /// The server a player's connection goes to, from the hostname they typed.
    pub fn route(&self, host: &str) -> Option<Arc<Instance>> {
        let proxy = self.ctx.proxy()?;
        let servers = self.instances.read().unwrap();
        let name = crate::proxy::route(
            host,
            servers.values().map(|i| (i.name.clone(), i.config().hostnames)),
            &proxy.domain(),
            proxy.default_server.trim(),
        )?;
        servers.get(&name).cloned()
    }

    /// What can be installed instead of the current jar.
    pub async fn updates(&self, name: &str) -> Result<UpdateInfo> {
        let inst = self.get(name).context("no such server")?;
        let cfg = inst.config();
        let mut info = UpdateInfo {
            version: cfg.version.clone(),
            build: cfg.build.clone(),
            latest_build: None,
            build_update: false,
            newer_versions: vec![],
            supported: cfg.kind != ServerKind::Custom,
        };
        if !info.supported {
            return Ok(info);
        }
        let current = crate::providers::version_key(&cfg.version);
        info.newer_versions = self
            .ctx
            .providers
            .versions(cfg.kind)
            .await?
            .into_iter()
            .filter(|v| crate::providers::version_key(v) > current)
            .collect();
        if cfg.kind != ServerKind::Vanilla {
            // A version can vanish from the API (e.g. a dropped pre-release):
            // then there is just no newer build to offer.
            if let Ok(r) = self.ctx.providers.resolve(cfg.kind, &cfg.version).await {
                info.build_update = r.build.is_some() && r.build != cfg.build;
                info.latest_build = r.build;
            }
        }
        Ok(info)
    }

    /// Check an update can be done, then do it in the background (stop,
    /// download, start again if it was running). `version` defaults to the
    /// current one, i.e. its newest build.
    pub async fn start_update(&self, name: &str, version: Option<String>) -> Result<Arc<Instance>> {
        let inst = self.get(name).context("no such server")?;
        let cfg = inst.config();
        if cfg.kind == ServerKind::Custom {
            bail!("custom servers bring their own jar: replace {} to update", inst.dir().join(&cfg.jar).display());
        }
        if inst.status() == Status::Installing {
            bail!("server '{name}' is already installing");
        }
        let version = version
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .unwrap_or(cfg.version);
        let resolved = self.ctx.providers.resolve(cfg.kind, &version).await?;
        if let Some(m) = cfg.java_override {
            crate::java::check_override(m, resolved.java_major)?;
        }
        let bg = inst.clone();
        tokio::spawn(async move {
            if let Err(e) = bg.update(version).await {
                bg.sys(format!("Update failed: {e:#}"));
            }
        });
        Ok(inst)
    }

    /// Sample CPU/memory of running servers every 2 seconds.
    pub fn spawn_stats(self: &Arc<Self>) {
        let weak = Arc::downgrade(self);
        tokio::spawn(async move {
            use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
            let Ok(mut sys) = System::new() else {
                tracing::warn!("process statistics unavailable on this system");
                return;
            };
            let mut tick = tokio::time::interval(Duration::from_secs(2));
            loop {
                tick.tick().await;
                let Some(mgr) = weak.upgrade() else { break };
                let running: Vec<(Arc<Instance>, Pid)> = mgr
                    .list()
                    .into_iter()
                    .filter_map(|i| i.pid().map(|p| (i, Pid::from_u32(p))))
                    .collect();
                if running.is_empty() {
                    continue;
                }
                let pids: Vec<Pid> = running.iter().map(|(_, p)| *p).collect();
                sys.refresh_processes_specifics(
                    ProcessesToUpdate::Some(&pids),
                    true,
                    ProcessRefreshKind::nothing().with_cpu().with_memory(),
                );
                for (inst, pid) in running {
                    if let Some(p) = sys.process(pid) {
                        inst.set_stats(p.cpu_usage(), p.memory());
                    }
                }
            }
        });
    }
}

fn check_proxy_protocol(kind: ServerKind, on: bool) -> Result<()> {
    if on && kind == ServerKind::Vanilla {
        bail!("vanilla servers can't read the PROXY protocol; use Paper, or Fabric with a proxy-protocol mod");
    }
    Ok(())
}
