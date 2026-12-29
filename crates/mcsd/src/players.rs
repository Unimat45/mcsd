//! Whitelist, operators and bans.
//!
//! Every server type keeps these in the same JSON files next to
//! server.properties. While a server runs it owns them (it rewrites them from
//! memory), so mcsd types the real console commands and waits until the file
//! shows the change; the server's reply becomes the error otherwise. While it
//! is stopped, mcsd edits the files directly, looking up player IDs (UUIDs)
//! from Mojang, or computing the offline ID for offline-mode servers.

use crate::instance::{Instance, Status};
use crate::logbuf::Stream;
use crate::paths::write_atomic;
use crate::properties::{self, Properties};
use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::net::IpAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::broadcast::error::RecvError;

const WHITELIST: &str = "whitelist.json";
const OPS: &str = "ops.json";
const BANNED_PLAYERS: &str = "banned-players.json";
const BANNED_IPS: &str = "banned-ips.json";

/// Time a running server gets to apply a command (it may look the player up
/// at Mojang first).
const COMMAND_TIMEOUT: Duration = Duration::from_secs(8);

#[derive(Serialize, Debug, utoipa::ToSchema)]
pub struct PlayersView {
    /// How changes are made right now.
    pub mode: EditMode,
    /// Players online now (running servers only).
    pub online: Vec<String>,
    /// `online-mode` in server.properties: player IDs come from Mojang.
    pub online_mode: bool,
    /// `white-list`: only listed players can join.
    pub whitelist_enabled: bool,
    /// `enforce-whitelist`: turning the whitelist on kicks players who aren't on it.
    pub enforce_whitelist: bool,
    pub whitelist: Vec<Player>,
    pub ops: Vec<Operator>,
    pub bans: Vec<Ban>,
    pub ip_bans: Vec<IpBan>,
}

#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum EditMode {
    /// Running: changes are console commands and apply at once.
    Live,
    /// Stopped: mcsd edits the files; they apply on the next start.
    Files,
    /// Starting, stopping or installing: wait.
    Busy,
}

#[derive(Serialize, Debug, utoipa::ToSchema)]
pub struct Player {
    pub name: String,
    pub uuid: String,
}

#[derive(Serialize, Debug, utoipa::ToSchema)]
pub struct Operator {
    pub name: String,
    pub uuid: String,
    /// Permission level, 1-4 (4 = every command).
    pub level: u8,
}

#[derive(Serialize, Debug, utoipa::ToSchema)]
pub struct Ban {
    pub name: String,
    pub uuid: String,
    pub reason: String,
    /// "yyyy-MM-dd HH:mm:ss ±zzzz", as Minecraft writes it.
    pub created: String,
    /// Who banned them (a player name, "Server" or "mcsd").
    pub source: String,
    /// "forever" or a date.
    pub expires: String,
}

#[derive(Serialize, Debug, utoipa::ToSchema)]
pub struct IpBan {
    pub ip: String,
    pub reason: String,
    pub created: String,
    pub source: String,
    pub expires: String,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, utoipa::ToSchema, clap::ValueEnum)]
#[serde(rename_all = "snake_case")]
pub enum PlayerActionKind {
    WhitelistAdd,
    WhitelistRemove,
    WhitelistOn,
    WhitelistOff,
    EnforceOn,
    EnforceOff,
    Op,
    Deop,
    Ban,
    Pardon,
    BanIp,
    PardonIp,
    Kick,
}

#[derive(Deserialize, Debug, utoipa::ToSchema)]
pub struct PlayerAction {
    pub action: PlayerActionKind,
    /// Player name (all actions except the on/off switches and IP bans).
    pub name: Option<String>,
    /// IP address (ban_ip / pardon_ip).
    pub ip: Option<String>,
    /// Shown to the player (ban, ban_ip, kick).
    pub reason: Option<String>,
}

pub fn mode(inst: &Instance) -> EditMode {
    match inst.status() {
        Status::Running => EditMode::Live,
        Status::Stopped | Status::Crashed | Status::Error => EditMode::Files,
        Status::Starting | Status::Stopping | Status::Installing => EditMode::Busy,
    }
}

pub fn view(inst: &Instance) -> Result<PlayersView> {
    let dir = inst.dir();
    let props = Properties::load(&dir.join(properties::FILE_NAME))?.unwrap_or_default();
    let flag = |key: &str, default: bool| props.get(key).map_or(default, |v| v.trim() == "true");
    let entries = |file: &str| read_list(&dir.join(file));
    let text = |e: &Value, k: &str| e[k].as_str().unwrap_or_default().to_string();

    let mut whitelist: Vec<Player> = entries(WHITELIST)?
        .iter()
        .map(|e| Player { name: text(e, "name"), uuid: text(e, "uuid") })
        .collect();
    let mut ops: Vec<Operator> = entries(OPS)?
        .iter()
        .map(|e| Operator {
            name: text(e, "name"),
            uuid: text(e, "uuid"),
            level: e["level"].as_u64().unwrap_or(4).clamp(1, 4) as u8,
        })
        .collect();
    let mut bans: Vec<Ban> = entries(BANNED_PLAYERS)?
        .iter()
        .map(|e| Ban {
            name: text(e, "name"),
            uuid: text(e, "uuid"),
            reason: text(e, "reason"),
            created: text(e, "created"),
            source: text(e, "source"),
            expires: text(e, "expires"),
        })
        .collect();
    let ip_bans: Vec<IpBan> = entries(BANNED_IPS)?
        .iter()
        .map(|e| IpBan {
            ip: text(e, "ip"),
            reason: text(e, "reason"),
            created: text(e, "created"),
            source: text(e, "source"),
            expires: text(e, "expires"),
        })
        .collect();
    let by_name = |a: &String, b: &String| a.to_lowercase().cmp(&b.to_lowercase());
    whitelist.sort_by(|a, b| by_name(&a.name, &b.name));
    ops.sort_by(|a, b| by_name(&a.name, &b.name));
    bans.sort_by(|a, b| by_name(&a.name, &b.name));

    Ok(PlayersView {
        mode: mode(inst),
        online: inst.info().players,
        online_mode: flag("online-mode", true),
        whitelist_enabled: flag("white-list", false),
        enforce_whitelist: flag("enforce-whitelist", false),
        whitelist,
        ops,
        bans,
        ip_bans,
    })
}

/// Apply one change. `props_lock` serialises server.properties edits with
/// the rest of mcsd.
pub async fn apply(
    inst: &Arc<Instance>,
    http: &reqwest::Client,
    props_lock: &tokio::sync::Mutex<()>,
    action: PlayerAction,
) -> Result<()> {
    use PlayerActionKind as K;
    let name = || -> Result<String> {
        let n = action.name.as_deref().map(str::trim).unwrap_or_default();
        check_name(n)?;
        Ok(n.to_string())
    };
    let ip = || -> Result<String> {
        let raw = action.ip.as_deref().map(str::trim).unwrap_or_default();
        let ip: IpAddr = raw.parse().map_err(|_| anyhow!("'{raw}' is not an IP address"))?;
        Ok(ip.to_string())
    };
    let reason = clean_reason(action.reason.as_deref())?;

    match mode(inst) {
        EditMode::Busy => bail!("wait until the server is running or stopped"),
        EditMode::Live => {
            let dir = inst.dir();
            let (cmd, done): (String, Box<dyn Fn() -> bool + Send>) = match action.action {
                K::WhitelistAdd => {
                    let n = name()?;
                    (format!("whitelist add {n}"), listed(&dir, WHITELIST, "name", &n, true))
                }
                K::WhitelistRemove => {
                    let n = name()?;
                    (format!("whitelist remove {n}"), listed(&dir, WHITELIST, "name", &n, false))
                }
                K::WhitelistOn | K::WhitelistOff => {
                    let on = action.action == K::WhitelistOn;
                    let file = dir.join(properties::FILE_NAME);
                    let want = on.to_string();
                    (
                        format!("whitelist {}", if on { "on" } else { "off" }),
                        Box::new(move || {
                            Properties::load(&file).ok().flatten().and_then(|p| p.get("white-list")).as_deref()
                                == Some(want.as_str())
                        }),
                    )
                }
                K::EnforceOn | K::EnforceOff => {
                    // No command for it, and the server rewrites server.properties
                    // from memory, so an edit now could be lost.
                    bail!("stop the server to change this setting")
                }
                K::Op => {
                    let n = name()?;
                    (format!("op {n}"), listed(&dir, OPS, "name", &n, true))
                }
                K::Deop => {
                    let n = name()?;
                    (format!("deop {n}"), listed(&dir, OPS, "name", &n, false))
                }
                K::Ban => {
                    let n = name()?;
                    (with_reason(format!("ban {n}"), &reason), listed(&dir, BANNED_PLAYERS, "name", &n, true))
                }
                K::Pardon => {
                    let n = name()?;
                    (format!("pardon {n}"), listed(&dir, BANNED_PLAYERS, "name", &n, false))
                }
                K::BanIp => {
                    let ip = ip()?;
                    (with_reason(format!("ban-ip {ip}"), &reason), listed(&dir, BANNED_IPS, "ip", &ip, true))
                }
                K::PardonIp => {
                    let ip = ip()?;
                    (format!("pardon-ip {ip}"), listed(&dir, BANNED_IPS, "ip", &ip, false))
                }
                K::Kick => {
                    let n = name()?;
                    let target = inst
                        .info()
                        .players
                        .into_iter()
                        .find(|p| p.eq_ignore_ascii_case(&n))
                        .ok_or_else(|| anyhow!("{n} is not online"))?;
                    let watch = inst.clone();
                    let gone = target.clone();
                    (
                        with_reason(format!("kick {target}"), &reason),
                        Box::new(move || !watch.info().players.contains(&gone)),
                    )
                }
            };
            run_and_wait(inst, &cmd, done).await
        }
        EditMode::Files => {
            // Look the player up before taking any lock: it's a network call.
            let profile = match action.action {
                K::WhitelistAdd | K::Op | K::Ban => {
                    let n = name()?;
                    let dir = inst.dir();
                    let online = Properties::load(&dir.join(properties::FILE_NAME))?
                        .unwrap_or_default()
                        .get("online-mode")
                        .is_none_or(|v| v.trim() == "true");
                    Some(if online { mojang_profile(http, &n).await? } else { (n.clone(), offline_uuid(&n)) })
                }
                _ => None,
            };
            let _life = inst.lock_lifecycle().await;
            if mode(inst) != EditMode::Files {
                bail!("the server just started: try again");
            }
            let _props = props_lock.lock().await;
            edit_files(inst, &action, profile, reason)
        }
    }
}

fn edit_files(inst: &Instance, action: &PlayerAction, profile: Option<(String, String)>, reason: Option<String>) -> Result<()> {
    use PlayerActionKind as K;
    let dir = inst.dir();
    let n = || action.name.as_deref().unwrap_or_default().trim().to_string();
    let now = || chrono::Local::now().format("%Y-%m-%d %H:%M:%S %z").to_string();
    let set_flag = |key: &str, on: bool| -> Result<()> {
        let path = dir.join(properties::FILE_NAME);
        let mut p = Properties::load(&path)?.unwrap_or_default();
        p.set(key, if on { "true" } else { "false" })?;
        p.save(&path)
    };
    let msg = match action.action {
        K::WhitelistOn | K::WhitelistOff => {
            let on = action.action == K::WhitelistOn;
            set_flag("white-list", on)?;
            format!("Whitelist turned {}.", if on { "on" } else { "off" })
        }
        K::EnforceOn | K::EnforceOff => {
            let on = action.action == K::EnforceOn;
            set_flag("enforce-whitelist", on)?;
            format!("Whitelist enforcement turned {}.", if on { "on" } else { "off" })
        }
        K::WhitelistAdd | K::Op | K::Ban => {
            let (name, uuid) = profile.context("missing player profile")?;
            let (file, entry, what) = match action.action {
                K::WhitelistAdd => (WHITELIST, json!({ "uuid": uuid, "name": name }), "the whitelist"),
                K::Op => {
                    let props = Properties::load(&dir.join(properties::FILE_NAME))?.unwrap_or_default();
                    let level = props
                        .get("op-permission-level")
                        .and_then(|v| v.trim().parse::<u8>().ok())
                        .filter(|l| (1..=4).contains(l))
                        .unwrap_or(4);
                    let e = json!({ "uuid": uuid, "name": name, "level": level, "bypassesPlayerLimit": false });
                    (OPS, e, "the operators")
                }
                _ => {
                    let e = json!({
                        "uuid": uuid, "name": name, "created": now(), "source": "mcsd", "expires": "forever",
                        "reason": reason.clone().unwrap_or_else(|| "Banned by an operator.".into()),
                    });
                    (BANNED_PLAYERS, e, "the ban list")
                }
            };
            let path = dir.join(file);
            let mut list = read_list(&path)?;
            // Same player under an old name (renamed account): replace it.
            list.retain(|e| e["uuid"].as_str() != Some(uuid.as_str()) && !same_name(e, &name));
            list.push(entry);
            write_list(&path, &list)?;
            format!("Added {name} to {what}.")
        }
        K::WhitelistRemove | K::Deop | K::Pardon => {
            let (file, what) = match action.action {
                K::WhitelistRemove => (WHITELIST, "the whitelist"),
                K::Deop => (OPS, "the operators"),
                _ => (BANNED_PLAYERS, "the ban list"),
            };
            let name = n();
            let path = dir.join(file);
            let mut list = read_list(&path)?;
            let before = list.len();
            list.retain(|e| !same_name(e, &name));
            if list.len() == before {
                bail!("{name} is not on {what}");
            }
            write_list(&path, &list)?;
            format!("Removed {name} from {what}.")
        }
        K::BanIp | K::PardonIp => {
            let raw = action.ip.as_deref().unwrap_or_default().trim();
            let ip: IpAddr = raw.parse().map_err(|_| anyhow!("'{raw}' is not an IP address"))?;
            let ip = ip.to_string();
            let path = dir.join(BANNED_IPS);
            let mut list = read_list(&path)?;
            let before = list.len();
            list.retain(|e| e["ip"].as_str() != Some(ip.as_str()));
            if action.action == K::BanIp {
                list.push(json!({
                    "ip": ip, "created": now(), "source": "mcsd", "expires": "forever",
                    "reason": reason.unwrap_or_else(|| "Banned by an operator.".into()),
                }));
                write_list(&path, &list)?;
                format!("Banned IP {ip}.")
            } else {
                if list.len() == before {
                    bail!("{ip} is not banned");
                }
                write_list(&path, &list)?;
                format!("Unbanned IP {ip}.")
            }
        }
        K::Kick => bail!("the server isn't running"),
    };
    inst.sys(format!("{msg} Applies when the server starts."));
    Ok(())
}

/// Send `cmd`, then wait until `done()` holds. If it never does, the server's
/// reply lines become the error.
async fn run_and_wait(inst: &Instance, cmd: &str, done: Box<dyn Fn() -> bool + Send>) -> Result<()> {
    let mut rx = inst.subscribe();
    inst.send_command(cmd).await?;
    let mut replies: Vec<String> = Vec::new();
    let deadline = tokio::time::Instant::now() + COMMAND_TIMEOUT;
    loop {
        if done() {
            return Ok(());
        }
        let wait = tokio::time::sleep(Duration::from_millis(200));
        tokio::select! {
            line = rx.recv() => match line {
                Ok(l) if matches!(l.stream, Stream::Out | Stream::Err) => replies.push(strip_prefix(&l.text)),
                Ok(_) | Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => bail!("the server stopped"),
            },
            _ = wait => {}
        }
        // A reply that is clearly a refusal: no need to wait out the timeout.
        if replies.iter().any(|r| is_refusal(r)) {
            // Let the file catch up in case it was a harmless "already" reply,
            // and collect the rest of the reply (warnings come before it).
            tokio::time::sleep(Duration::from_millis(300)).await;
            if done() {
                return Ok(());
            }
            while let Ok(l) = rx.try_recv() {
                if matches!(l.stream, Stream::Out | Stream::Err) {
                    replies.push(strip_prefix(&l.text));
                }
            }
            let last = replies.iter().rev().find(|r| is_refusal(r)).expect("checked above");
            bail!("{last}");
        }
        if tokio::time::Instant::now() >= deadline {
            match replies.into_iter().find(|r| !r.trim().is_empty()) {
                Some(r) => bail!("{r}"),
                None => bail!("the server didn't apply '{cmd}' (no reply within {}s)", COMMAND_TIMEOUT.as_secs()),
            }
        }
    }
}

/// Minecraft's replies when a command changes nothing or fails.
fn is_refusal(reply: &str) -> bool {
    const PATTERNS: &[&str] = &[
        "does not exist",
        "Nothing changed",
        "already",
        "is not whitelisted",
        "No player was found",
        "Invalid IP",
        "Unknown or incomplete command",
        "Incorrect argument",
        "<--[HERE]",
        "Couldn't find",
    ];
    PATTERNS.iter().any(|p| reply.contains(p))
}

/// "[12:00:01 INFO]: Added Steve" or "[12:00:01] [Server thread/INFO]: ..." -> "Added Steve".
fn strip_prefix(line: &str) -> String {
    let text = match line.find("]: ") {
        Some(i) if line.starts_with('[') => &line[i + 3..],
        _ => line,
    };
    // Paper 26 logs command replies as system chat.
    text.trim().trim_start_matches("System chat: ").to_string()
}

fn with_reason(cmd: String, reason: &Option<String>) -> String {
    match reason {
        Some(r) => format!("{cmd} {r}"),
        None => cmd,
    }
}

/// A check that `file` does (or doesn't) contain an entry whose `key` equals
/// `value` (case-insensitive).
fn listed(dir: &Path, file: &str, key: &'static str, value: &str, present: bool) -> Box<dyn Fn() -> bool + Send> {
    let path = dir.join(file);
    let value = value.to_lowercase();
    Box::new(move || {
        let found = read_list(&path)
            .unwrap_or_default()
            .iter()
            .any(|e| e[key].as_str().is_some_and(|v| v.to_lowercase() == value));
        found == present
    })
}

fn same_name(entry: &Value, name: &str) -> bool {
    entry["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(name))
}

/// Java names are 3-16 of [A-Za-z0-9_]; Geyser/Floodgate prefixes Bedrock
/// players with '.' (or another symbol), so allow a little more. Never spaces
/// or control characters: these go into console commands.
fn check_name(name: &str) -> Result<()> {
    let ok = (1..=20).contains(&name.len())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '*');
    if !ok {
        bail!("'{name}' is not a valid player name");
    }
    Ok(())
}

fn clean_reason(reason: Option<&str>) -> Result<Option<String>> {
    let Some(r) = reason.map(str::trim).filter(|r| !r.is_empty()) else { return Ok(None) };
    if r.chars().any(char::is_control) {
        bail!("the reason must be a single line");
    }
    if r.chars().count() > 200 {
        bail!("the reason is too long (200 characters max)");
    }
    Ok(Some(r.to_string()))
}

fn read_list(path: &Path) -> Result<Vec<Value>> {
    match std::fs::read_to_string(path) {
        Ok(text) if text.trim().is_empty() => Ok(vec![]),
        Ok(text) => match serde_json::from_str::<Value>(&text)
            .with_context(|| format!("{} is not valid JSON", path.display()))?
        {
            Value::Array(list) => Ok(list),
            _ => bail!("{} should contain a list", path.display()),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
    }
}

/// Written like Minecraft does: a pretty-printed array, two-space indent.
fn write_list(path: &Path, list: &[Value]) -> Result<()> {
    let mut text = serde_json::to_string_pretty(list)?;
    text.push('\n');
    write_atomic(path, text.as_bytes())
}

/// The player's correctly-cased name and UUID, from Mojang.
async fn mojang_profile(http: &reqwest::Client, name: &str) -> Result<(String, String)> {
    let url = format!("https://api.mojang.com/users/profiles/minecraft/{name}");
    let res = http
        .get(&url)
        .send()
        .await
        .context("couldn't reach Mojang to look up the player")?;
    match res.status().as_u16() {
        200 => {}
        204 | 404 => bail!("no Minecraft account is named '{name}'"),
        429 => bail!("Mojang is rate-limiting lookups: try again in a minute"),
        s => bail!("Mojang's player lookup failed (HTTP {s})"),
    }
    let v: Value = res.json().await.context("unexpected reply from Mojang")?;
    let id = v["id"].as_str().context("unexpected reply from Mojang")?;
    let real = v["name"].as_str().unwrap_or(name).to_string();
    Ok((real, dashed(id)?))
}

fn dashed(hex: &str) -> Result<String> {
    if hex.len() != 32 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        bail!("unexpected player ID '{hex}'");
    }
    let h = hex.to_lowercase();
    Ok(format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32]))
}

/// The UUID an offline-mode server gives `name`: Java's
/// `UUID.nameUUIDFromBytes("OfflinePlayer:" + name)` (MD5, version 3).
pub fn offline_uuid(name: &str) -> String {
    use md5::Digest;
    let mut b: [u8; 16] = md5::Md5::digest(format!("OfflinePlayer:{name}").as_bytes()).into();
    b[6] = (b[6] & 0x0f) | 0x30;
    b[8] = (b[8] & 0x3f) | 0x80;
    dashed(&hex::encode(b)).expect("16 bytes")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_uuids_match_minecraft() {
        // Logged by Paper 26.4.1 in offline mode for a test client.
        assert_eq!(offline_uuid("ProxyTester"), "4c4a6445-ae0e-3a98-931e-c8a9750063da");
    }

    #[test]
    fn strips_log_prefixes() {
        assert_eq!(strip_prefix("[12:00:01 INFO]: Added Steve to the whitelist"), "Added Steve to the whitelist");
        assert_eq!(strip_prefix("[12:00:01] [Server thread/INFO]: That player does not exist"), "That player does not exist");
        assert_eq!(strip_prefix("plain"), "plain");
        assert_eq!(strip_prefix("[12:04:29 INFO]: System chat: That player does not exist"), "That player does not exist");
        assert!(is_refusal("That player does not exist"));
        assert!(is_refusal("Nothing changed. The player is already an operator"));
        assert!(!is_refusal("Added Steve to the whitelist"));
    }

    #[test]
    fn validates_names_and_reasons() {
        assert!(check_name("Steve_01").is_ok());
        assert!(check_name(".BedrockGuy").is_ok());
        assert!(check_name("bad name").is_err());
        assert!(check_name("x; stop").is_err());
        assert!(check_name("").is_err());
        assert_eq!(clean_reason(Some("  griefing  ")).unwrap().as_deref(), Some("griefing"));
        assert_eq!(clean_reason(Some("   ")).unwrap(), None);
        assert!(clean_reason(Some("a\nstop")).is_err());
    }

    #[test]
    fn reads_and_writes_lists() {
        let dir = std::env::temp_dir().join(format!("mcsd-players-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(WHITELIST);
        assert!(read_list(&path).unwrap().is_empty());
        std::fs::write(&path, "").unwrap();
        assert!(read_list(&path).unwrap().is_empty());
        let list = vec![json!({ "uuid": "u1", "name": "Steve" })];
        write_list(&path, &list).unwrap();
        assert_eq!(read_list(&path).unwrap(), list);
        assert!(listed(&dir, WHITELIST, "name", "steve", true)());
        assert!(listed(&dir, WHITELIST, "name", "alex", false)());
        std::fs::write(&path, "{}").unwrap();
        assert!(read_list(&path).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
