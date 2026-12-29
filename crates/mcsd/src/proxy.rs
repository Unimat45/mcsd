//! Minecraft proxy: every server behind one port, routed by hostname.
//!
//! A Java Edition client opens every connection with a handshake packet that
//! holds the address the player typed. The proxy reads that one packet, picks
//! the server, replays the bytes it read and then copies bytes both ways
//! without looking at them again, so encryption, compression and mods are
//! untouched. When the server isn't running, the proxy answers the
//! server-list ping and the login itself with a message instead.
//!
//! Handshake (unchanged since 1.7): `VarInt length, VarInt id = 0,
//! VarInt protocol, String address, u16 port, VarInt next_state` where
//! next_state is 1 (status), 2 (login) or 3 (transfer, 1.20.5+).

use crate::config::{DaemonConfig, ProxyConfig};
use crate::instance::Status;
use crate::manager::Manager;
use crate::paths::{Paths, write_atomic};
use crate::registry::{self, ServerConfig, ServerKind};
use anyhow::{Context, Result, anyhow, bail};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

/// Time a client gets to send its handshake (slow clients hold a task).
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// Time to answer a ping/login ourselves when the server is down.
const REFUSE_TIMEOUT: Duration = Duration::from_secs(10);
/// A handshake is a few hundred bytes even with a 255-character hostname
/// and Forge's marker; anything bigger is not a Minecraft client.
const MAX_PACKET: usize = 4096;

/// Starts, stops and reconfigures the proxy while the daemon runs.
pub struct Control {
    mgr: Arc<Manager>,
    paths: Paths,
    /// Address of the daemon's own API (the proxy can't take its port).
    api_bind: String,
    listener: tokio::sync::Mutex<Option<Listening>>,
}

struct Listening {
    bind: String,
    addr: SocketAddr,
    task: JoinHandle<()>,
}

/// The proxy's settings and what it is doing.
#[derive(serde::Serialize, Debug, utoipa::ToSchema)]
pub struct ProxyStatus {
    pub config: ProxyConfig,
    /// Address the proxy is accepting players on; null when it is off.
    #[schema(required = true)]
    pub listening: Option<String>,
    /// Running servers whose PROXY protocol setting changes on their next
    /// restart (until then, players may not get in or their IPs are hidden).
    pub restart_needed: Vec<String>,
}

impl Control {
    pub fn new(mgr: Arc<Manager>, paths: Paths, api_bind: String) -> Self {
        Self { mgr, paths, api_bind, listener: tokio::sync::Mutex::new(None) }
    }

    /// Daemon start: listen if the proxy is enabled. A failure is fatal there.
    pub async fn start(&self) -> Result<()> {
        let cfg = self.mgr.ctx.proxy_config();
        if cfg.enabled {
            let l = listen(&cfg.bind, &self.mgr).await?;
            tracing::info!("Minecraft proxy listening on {}", l.addr);
            *self.listener.lock().await = Some(l);
        }
        Ok(())
    }

    pub async fn stop(&self) {
        if let Some(l) = self.listener.lock().await.take() {
            l.task.abort();
        }
    }

    pub async fn status(&self) -> ProxyStatus {
        let listening = self.listener.lock().await.as_ref().map(|l| l.addr.to_string());
        self.status_with(listening)
    }

    fn status_with(&self, listening: Option<String>) -> ProxyStatus {
        let config = self.mgr.ctx.proxy_config();
        let restart_needed = self
            .mgr
            .list()
            .iter()
            .filter(|i| i.status().is_active())
            .filter(|i| i.proxy_protocol_active() != (config.enabled && i.config().proxy_protocol))
            .map(|i| i.name.clone())
            .collect();
        ProxyStatus { config, listening, restart_needed }
    }

    /// Apply new settings right away and save them to config.toml. The old
    /// listener keeps running if the new address can't be used.
    pub async fn apply(&self, new: ProxyConfig) -> Result<ProxyStatus> {
        let new = self.validate(new)?;
        let mut listener = self.listener.lock().await;
        let old = self.mgr.ctx.proxy_config();
        let rebind = new.enabled && listener.as_ref().is_none_or(|l| l.bind != new.bind);
        if (!new.enabled || rebind)
            && let Some(l) = listener.take()
        {
            l.task.abort();
            let _ = l.task.await; // the socket is closed once the task is gone
        }
        if rebind {
            match listen(&new.bind, &self.mgr).await {
                Ok(l) => *listener = Some(l),
                Err(e) => {
                    if old.enabled {
                        *listener = listen(&old.bind, &self.mgr).await.ok();
                    }
                    return Err(e);
                }
            }
        }
        self.mgr.ctx.set_proxy_config(new.clone());
        let mut file = DaemonConfig::load_or_init(&self.paths)?;
        file.proxy = new;
        file.save(&self.paths)?;
        self.mgr.move_off_proxy_port().await;
        let listening = listener.as_ref().map(|l| l.addr.to_string());
        match &listening {
            Some(addr) => tracing::info!("Minecraft proxy settings changed; listening on {addr}"),
            None => tracing::info!("Minecraft proxy turned off"),
        }
        Ok(self.status_with(listening))
    }

    fn validate(&self, mut cfg: ProxyConfig) -> Result<ProxyConfig> {
        cfg.bind = cfg.bind.trim().to_string();
        let addr: SocketAddr = cfg
            .bind
            .parse()
            .map_err(|_| anyhow!("listen address must look like 0.0.0.0:25565"))?;
        cfg.domain = registry::normalize_hostnames(vec![cfg.domain.clone()])?.pop().unwrap_or_default();
        cfg.default_server = cfg.default_server.trim().to_string();
        if !cfg.default_server.is_empty() && self.mgr.get(&cfg.default_server).is_none() {
            bail!("there is no server named '{}'", cfg.default_server);
        }
        if !cfg.enabled {
            return Ok(cfg);
        }
        if self.api_bind.rsplit_once(':').and_then(|(_, p)| p.parse().ok()) == Some(addr.port()) {
            bail!("port {} is the dashboard's port", addr.port());
        }
        // Stopped servers on the port are moved; running ones would block it.
        if let Some(i) = self
            .mgr
            .list()
            .iter()
            .find(|i| i.config().port == addr.port() && i.status().is_active())
        {
            bail!("server '{}' is running on port {}: stop it or give it another port first", i.name, addr.port());
        }
        Ok(cfg)
    }
}

async fn listen(bind: &str, mgr: &Arc<Manager>) -> Result<Listening> {
    let listener = TcpListener::bind(bind)
        .await
        .with_context(|| format!("the Minecraft proxy cannot listen on {bind} (is another program using it?)"))?;
    let addr = listener.local_addr()?;
    let task = tokio::spawn(run(listener, mgr.clone()));
    Ok(Listening { bind: bind.to_string(), addr, task })
}

/// Accept players forever. Each connection gets its own task.
async fn run(listener: TcpListener, mgr: Arc<Manager>) {
    loop {
        match listener.accept().await {
            Ok((stream, peer)) => {
                let mgr = mgr.clone();
                tokio::spawn(async move {
                    if let Err(e) = handle(stream, peer, &mgr).await {
                        tracing::debug!(%peer, "proxy: {e:#}");
                    }
                });
            }
            Err(e) => {
                // e.g. out of file descriptors: back off instead of spinning.
                tracing::warn!("proxy: accept failed: {e}");
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        }
    }
}

async fn handle(mut client: TcpStream, peer: SocketAddr, mgr: &Manager) -> Result<()> {
    let _ = client.set_nodelay(true);
    let mut buf = Vec::with_capacity(512);
    let (hs, consumed) = tokio::time::timeout(HANDSHAKE_TIMEOUT, read_handshake(&mut client, &mut buf))
        .await
        .map_err(|_| anyhow!("no handshake within {}s", HANDSHAKE_TIMEOUT.as_secs()))??;
    let host = normalize_host(&hs.address);

    let Some(inst) = mgr.route(&host) else {
        tracing::debug!(%peer, host, "proxy: no server for this hostname");
        return refuse(client, buf, consumed, &hs, &format!("No server at {host}")).await;
    };
    let name = &inst.name;
    let not_ready = match inst.status() {
        Status::Running => None,
        Status::Starting => Some(format!("{name} is starting, try again in a moment")),
        Status::Stopping => Some(format!("{name} is stopping")),
        Status::Installing => Some(format!("{name} is being installed")),
        Status::Stopped | Status::Crashed | Status::Error => Some(format!("{name} is offline")),
    };
    if let Some(msg) = not_ready {
        return refuse(client, buf, consumed, &hs, &msg).await;
    }

    let cfg = inst.config();
    let mut backend = match tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect((Ipv4Addr::LOCALHOST, cfg.port))).await {
        Ok(Ok(s)) => s,
        Ok(Err(e)) => {
            tracing::warn!(server = %name, "proxy: cannot connect to 127.0.0.1:{}: {e}", cfg.port);
            return refuse(client, buf, consumed, &hs, &format!("{name} can't be reached right now")).await;
        }
        Err(_) => {
            tracing::warn!(server = %name, "proxy: timed out connecting to 127.0.0.1:{}", cfg.port);
            return refuse(client, buf, consumed, &hs, &format!("{name} can't be reached right now")).await;
        }
    };
    let _ = backend.set_nodelay(true);
    // What the process was started with: a server only reads the header after a restart.
    if inst.proxy_protocol_active() {
        let local = client.local_addr()?;
        backend.write_all(&proxy_header(peer, local)).await?;
    }
    // Everything read so far: the handshake and whatever followed it.
    backend.write_all(&buf).await?;
    tracing::debug!(%peer, host, server = %name, "proxy: connected");
    // Ends when either side closes; resets are a normal way for players to leave.
    let _ = tokio::io::copy_bidirectional(&mut client, &mut backend).await;
    Ok(())
}

/// Read until the first packet is complete. Returns it parsed, plus its size
/// in `buf` (which may hold more bytes after it).
async fn read_handshake(stream: &mut TcpStream, buf: &mut Vec<u8>) -> Result<(Handshake, usize)> {
    loop {
        if let Some((body, n)) = frame(buf)? {
            return Ok((parse_handshake(body)?, n));
        }
        read_more(stream, buf).await?;
    }
}

async fn read_more(stream: &mut TcpStream, buf: &mut Vec<u8>) -> Result<()> {
    let mut chunk = [0u8; 1024];
    let n = stream.read(&mut chunk).await?;
    if n == 0 {
        bail!("client closed the connection");
    }
    buf.extend_from_slice(&chunk[..n]);
    Ok(())
}

/// The body (id + data) of the next packet at `buf[*pos..]`, reading more if needed.
async fn next_packet(stream: &mut TcpStream, buf: &mut Vec<u8>, pos: &mut usize) -> Result<Vec<u8>> {
    loop {
        if let Some((body, n)) = frame(&buf[*pos..])? {
            let body = body.to_vec();
            *pos += n;
            return Ok(body);
        }
        read_more(stream, buf).await?;
    }
}

/// Answer for a server that can't take the player: a server-list entry
/// showing `msg`, or a login that ends with `msg` as the kick reason.
async fn refuse(mut client: TcpStream, mut buf: Vec<u8>, consumed: usize, hs: &Handshake, msg: &str) -> Result<()> {
    let reply = async {
        if hs.next_state == 1 {
            let status = serde_json::json!({
                // The client's own protocol: listed as compatible, not "outdated".
                "version": { "name": "mcsd", "protocol": hs.protocol },
                "players": { "max": 0, "online": 0 },
                "description": { "text": msg, "color": "gray" },
            });
            let mut pos = consumed;
            next_packet(&mut client, &mut buf, &mut pos).await?; // Status Request
            client.write_all(&packet(0x00, &string_field(&status.to_string()))).await?;
            let ping = next_packet(&mut client, &mut buf, &mut pos).await?;
            if ping.first() == Some(&0x01) {
                // Pong: same id and payload as the Ping.
                client.write_all(&framed(&ping)).await?;
            }
        } else {
            // Login Disconnect (still JSON text in the login state on every version).
            let reason = serde_json::json!({ "text": msg });
            client.write_all(&packet(0x00, &string_field(&reason.to_string()))).await?;
        }
        client.flush().await?;
        anyhow::Ok(())
    };
    tokio::time::timeout(REFUSE_TIMEOUT, reply).await.map_err(|_| anyhow!("client went quiet"))??;
    let _ = client.shutdown().await;
    // Closing with unread input would reset the connection and could drop our
    // reply before the client reads it: drain until the client hangs up.
    let mut sink = [0u8; 512];
    let _ = tokio::time::timeout(Duration::from_secs(2), async {
        while matches!(client.read(&mut sink).await, Ok(n) if n > 0) {}
    })
    .await;
    Ok(())
}

// ------------------------------------------------------------------ routing

/// The hostname a player typed, as the proxy compares it: Forge's `\0FML\0`
/// marker and a trailing dot removed, lowercased.
pub fn normalize_host(address: &str) -> String {
    let host = address.split('\0').next().unwrap_or_default();
    host.trim()
        .trim_end_matches('.')
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase()
}

/// Pick a server for `host`, in order: a server listing it in its
/// hostnames, `<name>.<domain>` (or the first label when there is no
/// domain), the default server, the only server.
pub fn route(
    host: &str,
    servers: impl Iterator<Item = (String, Vec<String>)>,
    domain: &str,
    default_server: &str,
) -> Option<String> {
    let servers: Vec<(String, Vec<String>)> = servers.collect();
    if let Some((name, _)) = servers.iter().find(|(_, hosts)| hosts.iter().any(|h| h == host)) {
        return Some(name.clone());
    }
    let label = if domain.is_empty() {
        // A bare IP's first "label" is just a number.
        if host.parse::<IpAddr>().is_ok() { None } else { host.split('.').next() }
    } else {
        host.strip_suffix(domain)
            .and_then(|s| s.strip_suffix('.'))
            .filter(|s| !s.contains('.'))
    };
    if let Some(label) = label
        && let Some((name, _)) = servers.iter().find(|(n, _)| n == label)
    {
        return Some(name.clone());
    }
    if !default_server.is_empty() {
        return servers.iter().find(|(n, _)| n == default_server).map(|(n, _)| n.clone());
    }
    match servers.as_slice() {
        [(only, _)] => Some(only.clone()),
        _ => None,
    }
}

/// Hostnames that certainly reach this server, for display.
pub fn addresses(proxy: &ProxyConfig, cfg: &ServerConfig) -> Vec<String> {
    let domain = proxy.domain();
    let mut out = Vec::new();
    if !domain.is_empty() {
        out.push(format!("{}.{domain}", cfg.name));
    }
    out.extend(cfg.hostnames.iter().filter(|h| !out.contains(h)).cloned().collect::<Vec<_>>());
    out
}

// ----------------------------------------------------------------- protocol

#[derive(Debug, PartialEq)]
pub struct Handshake {
    pub protocol: i32,
    pub address: String,
    pub port: u16,
    pub next_state: i32,
}

/// `Ok(None)`: more bytes needed.
fn read_varint(buf: &[u8]) -> Result<Option<(i32, usize)>> {
    let mut value: u32 = 0;
    for i in 0..5 {
        let Some(&b) = buf.get(i) else { return Ok(None) };
        value |= u32::from(b & 0x7f) << (7 * i);
        if b & 0x80 == 0 {
            return Ok(Some((value as i32, i + 1)));
        }
    }
    bail!("VarInt longer than 5 bytes")
}

fn write_varint(out: &mut Vec<u8>, value: i32) {
    let mut v = value as u32;
    loop {
        if v & !0x7f == 0 {
            out.push(v as u8);
            return;
        }
        out.push((v & 0x7f) as u8 | 0x80);
        v >>= 7;
    }
}

/// The first packet in `buf`: its body and the bytes it takes, or `None`
/// until it has fully arrived.
fn frame(buf: &[u8]) -> Result<Option<(&[u8], usize)>> {
    let Some((len, n)) = read_varint(buf)? else { return Ok(None) };
    if len < 1 || len as usize > MAX_PACKET {
        bail!("not a Minecraft client (packet length {len})");
    }
    let end = n + len as usize;
    Ok((buf.len() >= end).then(|| (&buf[n..end], end)))
}

fn parse_handshake(body: &[u8]) -> Result<Handshake> {
    let mut r = Cursor { buf: body, pos: 0 };
    let id = r.varint()?;
    if id != 0 {
        bail!("not a Minecraft client (first packet id {id:#x})");
    }
    let protocol = r.varint()?;
    let address = r.string()?;
    let port = r.u16()?;
    let next_state = r.varint()?;
    if !(1..=3).contains(&next_state) {
        bail!("unknown handshake intent {next_state}");
    }
    Ok(Handshake { protocol, address, port, next_state })
}

struct Cursor<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl Cursor<'_> {
    fn varint(&mut self) -> Result<i32> {
        let (v, n) = read_varint(&self.buf[self.pos..])?.context("truncated packet")?;
        self.pos += n;
        Ok(v)
    }
    fn string(&mut self) -> Result<String> {
        let len = usize::try_from(self.varint()?).map_err(|_| anyhow!("negative string length"))?;
        let bytes = self.buf.get(self.pos..self.pos + len).context("truncated packet")?;
        self.pos += len;
        String::from_utf8(bytes.to_vec()).context("hostname is not UTF-8")
    }
    fn u16(&mut self) -> Result<u16> {
        let b = self.buf.get(self.pos..self.pos + 2).context("truncated packet")?;
        self.pos += 2;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }
}

fn string_field(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() + 3);
    write_varint(&mut out, s.len() as i32);
    out.extend_from_slice(s.as_bytes());
    out
}

/// A body (id + data) with its length prefix.
fn framed(body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len() + 3);
    write_varint(&mut out, body.len() as i32);
    out.extend_from_slice(body);
    out
}

fn packet(id: i32, data: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(data.len() + 1);
    write_varint(&mut body, id);
    body.extend_from_slice(data);
    framed(&body)
}

/// PROXY protocol v2 header (what Paper's `proxy-protocol` expects): the
/// player's address and the address they connected to.
fn proxy_header(src: SocketAddr, dst: SocketAddr) -> Vec<u8> {
    const SIGNATURE: &[u8; 12] = b"\r\n\r\n\0\r\nQUIT\n";
    let unmap = |a: SocketAddr| match a.ip() {
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => SocketAddr::new(v4.into(), a.port()),
            None => a,
        },
        IpAddr::V4(_) => a,
    };
    let (src, dst) = (unmap(src), unmap(dst));
    let mut out = SIGNATURE.to_vec();
    out.push(0x21); // version 2, PROXY command
    match (src.ip(), dst.ip()) {
        (IpAddr::V4(s), IpAddr::V4(d)) => {
            out.push(0x11); // TCP over IPv4
            out.extend_from_slice(&12u16.to_be_bytes());
            out.extend_from_slice(&s.octets());
            out.extend_from_slice(&d.octets());
        }
        (s, d) => {
            let v6 = |ip: IpAddr| match ip {
                IpAddr::V4(v4) => v4.to_ipv6_mapped(),
                IpAddr::V6(v6) => v6,
            };
            out.push(0x21); // TCP over IPv6
            out.extend_from_slice(&36u16.to_be_bytes());
            out.extend_from_slice(&v6(s).octets());
            out.extend_from_slice(&v6(d).octets());
        }
    }
    out.extend_from_slice(&src.port().to_be_bytes());
    out.extend_from_slice(&dst.port().to_be_bytes());
    out
}

// -------------------------------------------------------------- Paper config

const PAPER_GLOBAL: &str = "config/paper-global.yml";

/// Make Paper (1.19+) expect the PROXY header exactly when the proxy sends
/// one: a server expecting it rejects plain connections, and one that doesn't
/// reads the header as garbage. Edits `proxies.proxy-protocol` in place
/// (creating the file for a Paper server that never started) and returns a
/// line for the console when something changed or needs attention.
pub fn sync_paper_config(dir: &Path, kind: ServerKind, enabled: bool) -> Result<Option<String>> {
    let path = dir.join(PAPER_GLOBAL);
    match std::fs::read_to_string(&path) {
        Ok(text) => match set_proxy_protocol(&text, enabled) {
            Some(new) if new != text => {
                write_atomic(&path, new.as_bytes())?;
                Ok(Some(format!("Set proxies.proxy-protocol: {enabled} in {PAPER_GLOBAL}.")))
            }
            Some(_) => Ok(None),
            None if enabled => Ok(Some(format!(
                "PROXY protocol is on but {PAPER_GLOBAL} has no proxy-protocol setting: turn it on there, or players can't join."
            ))),
            None => Ok(None),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if !(enabled && kind == ServerKind::Paper) {
                return Ok(None);
            }
            // Paper fills in every other setting on first start.
            std::fs::create_dir_all(path.parent().unwrap())?;
            write_atomic(&path, b"proxies:\n  proxy-protocol: true\n")?;
            Ok(Some(format!("Created {PAPER_GLOBAL} with proxies.proxy-protocol: true.")))
        }
        Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
    }
}

/// `text` with every `proxy-protocol:` line set to `on`, keeping indentation
/// and line endings. `None` if there is no such line.
fn set_proxy_protocol(text: &str, on: bool) -> Option<String> {
    let mut found = false;
    let out: String = text
        .split_inclusive('\n')
        .map(|line| {
            let trimmed = line.trim_start();
            if !trimmed.starts_with("proxy-protocol:") {
                return line.to_string();
            }
            found = true;
            let indent = &line[..line.len() - trimmed.len()];
            let eol = if line.ends_with("\r\n") {
                "\r\n"
            } else if line.ends_with('\n') {
                "\n"
            } else {
                ""
            };
            format!("{indent}proxy-protocol: {on}{eol}")
        })
        .collect();
    found.then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn handshake_bytes(protocol: i32, address: &str, port: u16, next: i32) -> Vec<u8> {
        let mut data = Vec::new();
        write_varint(&mut data, protocol);
        data.extend(string_field(address));
        data.extend(port.to_be_bytes());
        write_varint(&mut data, next);
        packet(0x00, &data)
    }

    #[test]
    fn varints_roundtrip() {
        for v in [0, 1, 127, 128, 255, 25565, 2097151, i32::MAX, -1, i32::MIN] {
            let mut buf = Vec::new();
            write_varint(&mut buf, v);
            assert_eq!(read_varint(&buf).unwrap(), Some((v, buf.len())), "{v}");
        }
        assert_eq!(read_varint(&[0x80, 0x80]).unwrap(), None);
        assert!(read_varint(&[0xff; 6]).is_err());
    }

    #[test]
    fn parses_a_handshake_and_keeps_what_follows() {
        let mut buf = handshake_bytes(774, "Survival.Example.com.\0FML2\0", 25565, 2);
        let hs_len = buf.len();
        buf.extend(packet(0x00, b"login start"));
        let (body, n) = frame(&buf).unwrap().unwrap();
        assert_eq!(n, hs_len);
        let hs = parse_handshake(body).unwrap();
        assert_eq!(hs.protocol, 774);
        assert_eq!(hs.port, 25565);
        assert_eq!(hs.next_state, 2);
        assert_eq!(normalize_host(&hs.address), "survival.example.com");
    }

    #[test]
    fn waits_for_partial_packets_and_rejects_junk() {
        let buf = handshake_bytes(774, "a.b", 25565, 1);
        for cut in 0..buf.len() {
            assert!(frame(&buf[..cut]).unwrap().is_none(), "cut at {cut}");
        }
        // An HTTP request: 'G' reads as length 71, then the packet id is 'E'.
        let http = b"GET / HTTP/1.1\r\nHost: survival.example.com\r\nUser-Agent: curl/8.0\r\nAccept: */*\r\n\r\n";
        let (body, _) = frame(http).unwrap().unwrap();
        assert!(parse_handshake(body).is_err());
        let mut huge = Vec::new();
        write_varint(&mut huge, 1_000_000);
        assert!(frame(&huge).is_err());
        // Right length, wrong packet id.
        assert!(parse_handshake(&[0x05, 0x00]).is_err());
    }

    fn servers(list: &[(&str, &[&str])]) -> impl Iterator<Item = (String, Vec<String>)> {
        list.iter()
            .map(|(n, h)| (n.to_string(), h.iter().map(|s| s.to_string()).collect()))
            .collect::<Vec<_>>()
            .into_iter()
    }

    #[test]
    fn routes_by_hostname() {
        let list: &[(&str, &[&str])] = &[("survival", &[]), ("creative", &["build.example.com"])];
        let r = |host: &str, domain: &str, default: &str| route(host, servers(list), domain, default);
        // No domain: first label.
        assert_eq!(r("survival.10.0.0.5.nip.io", "", "").as_deref(), Some("survival"));
        assert_eq!(r("creative.anything", "", "").as_deref(), Some("creative"));
        // Explicit hostnames win.
        assert_eq!(r("build.example.com", "mc.example.com", "").as_deref(), Some("creative"));
        // With a domain, only <name>.<domain>.
        assert_eq!(r("survival.mc.example.com", "mc.example.com", "").as_deref(), Some("survival"));
        assert_eq!(r("survival.other.com", "mc.example.com", ""), None);
        assert_eq!(r("x.survival.mc.example.com", "mc.example.com", ""), None);
        // Fallbacks.
        assert_eq!(r("10.0.0.5", "", ""), None);
        assert_eq!(r("10.0.0.5", "", "creative").as_deref(), Some("creative"));
        assert_eq!(r("10.0.0.5", "", "missing"), None);
        let one: &[(&str, &[&str])] = &[("solo", &[])];
        assert_eq!(route("192.168.1.2", servers(one), "", "").as_deref(), Some("solo"));
        assert_eq!(route("anything.example.com", servers(one), "mc.example.com", "").as_deref(), Some("solo"));
    }

    #[test]
    fn builds_proxy_v2_headers() {
        let h = proxy_header("203.0.113.7:51000".parse().unwrap(), "10.0.0.5:25565".parse().unwrap());
        assert_eq!(&h[..12], b"\r\n\r\n\0\r\nQUIT\n");
        assert_eq!(&h[12..16], &[0x21, 0x11, 0, 12]);
        assert_eq!(&h[16..20], &[203, 0, 113, 7]);
        assert_eq!(&h[20..24], &[10, 0, 0, 5]);
        assert_eq!(&h[24..], &[0xC7, 0x38, 0x63, 0xDD]);
        // IPv4-mapped addresses (dual-stack sockets) are sent as IPv4.
        let h = proxy_header("[::ffff:1.2.3.4]:1".parse().unwrap(), "[::ffff:5.6.7.8]:2".parse().unwrap());
        assert_eq!(h[13], 0x11);
        let h = proxy_header("[2001:db8::1]:1".parse().unwrap(), "10.0.0.5:2".parse().unwrap());
        assert_eq!(&h[13..16], &[0x21, 0, 36]);
        assert_eq!(h.len(), 16 + 36);
    }

    #[test]
    fn edits_paper_proxy_protocol() {
        let yml = "_version: 29\r\nproxies:\r\n  bungee-cord:\r\n    online-mode: true\r\n  proxy-protocol: false\r\n  velocity:\r\n    enabled: false\r\n";
        let on = set_proxy_protocol(yml, true).unwrap();
        assert_eq!(on, yml.replace("proxy-protocol: false", "proxy-protocol: true"));
        assert_eq!(set_proxy_protocol(&on, false).unwrap(), yml);
        assert_eq!(set_proxy_protocol("proxies:\n  velocity: {}\n", true), None);
    }

    #[test]
    fn syncs_paper_config_files() {
        let dir = std::env::temp_dir().join(format!("mcsd-proxy-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // Not Paper, or off: nothing to do.
        assert_eq!(sync_paper_config(&dir, ServerKind::Fabric, true).unwrap(), None);
        assert_eq!(sync_paper_config(&dir, ServerKind::Paper, false).unwrap(), None);
        assert!(!dir.join(PAPER_GLOBAL).exists());
        // Paper that never started: the file is created.
        assert!(sync_paper_config(&dir, ServerKind::Paper, true).unwrap().is_some());
        let text = std::fs::read_to_string(dir.join(PAPER_GLOBAL)).unwrap();
        assert!(text.contains("proxy-protocol: true"));
        assert_eq!(sync_paper_config(&dir, ServerKind::Paper, true).unwrap(), None);
        assert!(sync_paper_config(&dir, ServerKind::Paper, false).unwrap().is_some());
        let text = std::fs::read_to_string(dir.join(PAPER_GLOBAL)).unwrap();
        assert!(text.contains("proxy-protocol: false"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
