# mcsd

A pm2-style daemon for Minecraft servers: create, run and supervise Paper,
Vanilla, Fabric or custom servers from a CLI or a web dashboard. It ships as
a single binary for Windows, Linux and macOS, with the dashboard embedded.

```
crates/mcsd/   Rust daemon + CLI (tokio, axum)
web/           React dashboard (Vite + TanStack, embedded into the binary)
```

## Features

- **One-command servers**: downloads the jar (Mojang / PaperMC Fill v3 /
  Fabric meta, checksums verified), writes `eula.txt` and `server.properties`.
- **Java handled for you**: works out which Java version each Minecraft
  version needs (Mojang/Paper metadata), uses an installed JDK if it matches,
  and otherwise downloads Eclipse Temurin into the data dir.
- **Supervision**: live state tracking (starting → running on `Done (…)!`),
  player list, CPU/RAM per server, crash restart with backoff (2s → 60s,
  gives up after 5 crashes in 10 minutes), `/stop` in-game is respected.
- **Graceful everywhere**: stopping sends `stop` on stdin (worlds get saved)
  and only kills after a timeout. Stopping the daemon stops all servers
  gracefully and restarts them on the next boot.
- **No orphans**: on Windows, a kill-on-close Job Object ties the servers to
  the daemon. On Linux, `PR_SET_PDEATHSIG` does it. Elsewhere, leftover PIDs
  are cleaned up on the next boot.
- **Logs**: console output goes to rotating files
  (`logs/servers/<name>/console.log`, 10 MB × 5) and to an in-memory ring
  buffer of 2000 lines. The dashboard backfills from the buffer, then streams
  over WebSocket.
- **Service install**: systemd (user or system), launchd, or Windows service.
- **One port for every server**: a built-in proxy on 25565 sends each player
  to the right server by the hostname they typed (see below).
- **Players**: whitelist, operators and bans (players and IPs) from the
  dashboard's Players tab, plus kick/ban/op buttons for whoever is online.
  Running servers get the real console commands, so changes apply at once.
  Stopped servers get their JSON files edited, with player IDs looked up
  from Mojang (or computed, in offline mode). CLI:
  `mcsd players <name> [whitelist-add|ban|op|kick|... <player|ip>] [--reason]`.
- **Updates**: the dashboard's Version tab shows when a newer Paper build or
  Fabric loader is out and installs it in one click (a running server is
  stopped and started again). Switching Minecraft versions warns before
  upgrading or downgrading a world. CLI: `mcsd update <name> [--version V] [--check]`.

## Quick start

```sh
bun install && (cd web && bun run build)
cargo build --release
./target/release/mcsd daemon                 # foreground; Ctrl+C stops servers gracefully
./target/release/mcsd dashboard              # prints the login token for http://127.0.0.1:8765
```

CLI (in another terminal):

```sh
mcsd create survival --kind paper --memory 4096 --accept-eula --start --autostart
mcsd ls
mcsd logs survival -f
mcsd send survival say hello
mcsd stop survival
mcsd set survival --memory 6144 --jvm-arg=-XX:+UseG1GC
mcsd versions fabric
mcsd java ls
mcsd service install            # start at boot (Windows: elevated prompt)
```

To run a Forge/NeoForge/Purpur server, use `--kind custom --jar path/to/server.jar --version 1.21.1`.

## Docker

```sh
docker compose up -d --build              # uses compose.yaml
docker compose exec mcsd mcsd dashboard   # prints the login token
docker compose exec mcsd mcsd ls          # any CLI command works the same way
```

The dashboard is on port 8765 and every Minecraft server is reachable on
25565 through the proxy (`<server>.<your-domain>`, or
`<server>.<ip>.nip.io`). Data (servers, worlds, downloaded Java) lives in the
`mcsd-data` volume at `/data`.

- **Stopping**: mcsd saves and stops every server on `docker stop`. Keep
  `stop_grace_period: 2m` (or `docker run --stop-timeout 120`): Docker's
  default of 10 seconds can kill a server with a big world mid-save.
- **User**: the container runs as uid 1000, not root. A named volume just
  works. With a bind mount (`./data:/data`), the folder must be writable by
  uid 1000. With rootless Docker, use a named volume (uid 1000 in the
  container isn't your user on the host).
- **Without compose**: `docker build -t mcsd .`, then
  `docker run -d --name mcsd --stop-timeout 120 -p 8765:8765 -p 25565:25565 -v mcsd-data:/data mcsd`.
- `TZ` (e.g. `America/Toronto`) sets the time shown in server logs.
  `MCSD_BIND` (default `0.0.0.0:8765` in the image) moves the dashboard.

## Data directory

Defaults to the OS app-data dir. Override it with `--data-dir` or `MCSD_HOME`.

| OS      | Default                                   |
|---------|-------------------------------------------|
| Windows | `%APPDATA%\mcsd\data`                     |
| Linux   | `~/.local/share/mcsd`                     |
| macOS   | `~/Library/Application Support/mcsd`      |

Inside it:

- `config.toml`: listen address, API token and `[proxy]` settings
- `servers.json`: the registry
- `servers/<name>/`: server files
- `logs/`
- `java/`: runtimes downloaded by mcsd

## One port, many servers (proxy)

A Minecraft client sends the address the player typed as the very first
thing on every connection. mcsd listens on one port (25565 by default), reads
that address, and passes the connection to the matching server, which runs on
its own internal port. After that first packet the proxy only copies bytes,
so online-mode, encryption and mods work as usual. Java Edition only: Bedrock
doesn't send a hostname.

These settings are also on the dashboard's Settings page, which applies
changes right away (no restart) and saves them to `config.toml`.

```toml
# config.toml (restart the daemon after editing by hand)
[proxy]
enabled = true
bind = "0.0.0.0:25565"
domain = "mc.example.com"   # survival.mc.example.com -> server "survival"
default_server = "lobby"    # bare IPs and unknown names ("" = the only server, if just one)
```

Which server a player reaches, in order:

1. a server listing the hostname in its extra hostnames
   (`mcsd set survival --hostname play.example.com`, or the dashboard's Settings);
2. `<name>.<domain>`. With `domain = ""`, the first part of any hostname is
   used instead, so `survival.10.0.0.5.nip.io` works with no DNS setup at all;
3. `default_server`, or the only server if there is exactly one.

For your own domain, add a wildcard DNS record (`*.mc.example.com`) pointing
at the host. On a LAN, Pi-hole or your router can do the same. Avoid `.local`
names: they belong to mDNS and many devices won't resolve them.

When a server is stopped, starting or installing, the proxy answers by itself:
the server list shows "survival is offline", and joining gets that message
instead of a connection error.

- **Ports**: new installs have the proxy on. On an existing install, add the
  `[proxy]` section; a server already on the proxy's port is moved to the next
  free one when the daemon starts. New servers get ports from 25566 up, and
  only the proxy's port needs to be open in a firewall or published from
  Docker.
- **Real player IPs**: by default servers see every player as coming from
  127.0.0.1. With `proxy_protocol` on (the default for new Paper servers;
  `mcsd set <name> --proxy-protocol true`), the proxy sends a PROXY protocol v2
  header and mcsd sets `proxies.proxy-protocol` in Paper's
  `config/paper-global.yml` on every start (Paper 1.19+). Vanilla can't do
  this. Fabric needs a mod, and custom servers must be set up by hand. A
  server expecting the header refuses direct connections, so players must
  join through the proxy.

## Security

The API listens on `127.0.0.1:8765` by default, and every call needs the
bearer token from `config.toml`. Anyone with the token has console access,
which on most servers means operator rights. If you change `bind` to expose
it, put a TLS reverse proxy in front of it.

To manage a remote host without exposing the API, tunnel it over SSH and
paste the token printed by `mcsd dashboard` (run on that host):

```sh
ssh -L 8765:127.0.0.1:8765 user@minecraft-host   # then open http://127.0.0.1:8765
```

## Development

Tasks are in the [justfile](justfile) (`cargo install just`, then `just` lists them):

```sh
just install      # bun install for the dashboard (once)
just dev          # debug daemon on ./.dev, port 8766, token "dev" (your real servers are untouched)
just dev-web      # dashboard with hot reload on http://localhost:5173 (proxies to the dev daemon)
just cli ls       # CLI against the dev daemon
just check        # tsc + clippy (warnings = errors) + tests, same as CI
just api          # regenerate web/openapi.json + TypeScript types after changing the HTTP API
just build        # release binary with the dashboard embedded
```

A debug daemon serves `web/build` from disk: after `just web`, reload the page.

## Releases

`.github/workflows/build.yml` runs when `main` changes (i.e. when `develop` is
merged into it), on `v*` tags, and manually from the Actions tab. Pull requests
and other branches don't trigger it; run `just check` locally instead. It
checks the dashboard, lints and tests on Windows, Linux and macOS, then builds:

| Target | Runner |
|---|---|
| `x86_64-pc-windows-msvc` | windows |
| `x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu` | ubuntu + cargo-zigbuild (glibc 2.17, runs on old distros) |
| `aarch64-apple-darwin`, `x86_64-apple-darwin` | macos |

Pushing a `v*` tag (`git tag v0.1.0 && git push --tags`) publishes a GitHub
release with the archives and `SHA256SUMS`. Tags with a `-` (`v0.2.0-rc1`) are
marked as pre-releases.

## Cross-compiling locally

`ring` (TLS) needs a C toolchain for the target. The easiest option is
[cargo-zigbuild](https://github.com/rust-cross/cargo-zigbuild):

```sh
pip install ziglang && cargo install --locked cargo-zigbuild
rustup target add x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu
just dist-linux   # x86_64 + arm64 (Raspberry Pi / ARM VPS), glibc 2.17
```

macOS binaries need Apple's SDK to link: build them on a Mac or let CI do it.

## API

All routes are under `/api`, with `Authorization: Bearer <token>`. WebSockets
take `?token=` instead.

| Method | Path | |
|---|---|---|
| GET | `/health` | public |
| GET/POST | `/servers` | list / create (`{name, kind, version, memory_mb, port, accept_eula, autostart, start, hostnames, proxy_protocol}`) |
| GET/PATCH/DELETE | `/servers/{name}` | info / update / remove (`?delete_files=true`) |
| POST | `/servers/{name}/start\|stop\|restart` | `?wait=false` returns immediately |
| POST | `/servers/{name}/kill\|reinstall` | |
| GET/POST | `/servers/{name}/players` | whitelist, ops, bans, online players / `{action, name?, ip?, reason?}` (`whitelist_add`, `op`, `ban`, `ban_ip`, `kick`, ...) |
| GET | `/servers/{name}/updates` | installed build, newest build, newer Minecraft versions |
| POST | `/servers/{name}/update` | `{version?}`: newest build of the current (or given) version; stops/restarts a running server |
| POST | `/servers/{name}/command` | `{command}` |
| GET | `/servers/{name}/logs` | `?tail=200` or `?after=<seq>` |
| GET/PATCH/PUT | `/servers/{name}/properties` | read server.properties / `{set: {k: v}, remove: [k]}` (keeps comments & order) / `{raw}` replaces the file. `server-port` stays in sync with mcsd's port |
| GET (WS) | `/servers/{name}/console` | backlog + live lines; text frames are commands |
| GET | `/versions/{kind}` | available versions |
| GET/POST | `/java`, `/java/install` | runtimes / `{major}` |
| GET | `/system` | host info and proxy settings |
| GET/PUT | `/settings/proxy` | proxy settings + state / change them (applied live, saved to config.toml) |

## License

GPL-3.0-only. See [LICENSE](LICENSE).
