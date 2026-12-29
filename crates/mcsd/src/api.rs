//! HTTP + WebSocket API under `/api`. Every route except `/api/health`
//! requires `Authorization: Bearer <token>` (or `?token=` for WebSockets,
//! since browsers can't set headers on them).

use crate::instance::{Instance, ServerInfo};
use crate::config::ProxyConfig;
use crate::java::JavaRuntime;
use crate::logbuf::{LogLine, Stream};
use crate::manager::{CreateRequest, Manager, PropertiesEdit, PropertiesView, UpdateInfo, UpdateRequest};
use crate::players::{PlayerAction, PlayersView};
use crate::proxy::{self, ProxyStatus};
use crate::registry::ServerKind;
use crate::web;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::sync::broadcast::error::RecvError;
use utoipa::openapi::security::{HttpAuthScheme, HttpBuilder, SecurityScheme};
use utoipa::{IntoParams, Modify, OpenApi, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

#[derive(Clone)]
pub struct AppState {
    pub mgr: Arc<Manager>,
    pub proxy: Arc<proxy::Control>,
    pub token: Arc<String>,
}

/// The machine-readable description of the API. `web/openapi.json` is a
/// checked-in copy of it (see the `openapi_is_up_to_date` test), and the
/// dashboard's TypeScript types are generated from that file.
#[derive(OpenApi)]
#[openapi(
    info(
        title = "mcsd",
        description = "HTTP API of the mcsd daemon. Every route except /api/health needs `Authorization: Bearer <token>`.",
        // The API revision, not the crate version: the spec must not change on every release.
        version = "1",
    ),
    modifiers(&SecurityAddon),
    security(("bearer" = []))
)]
struct ApiDoc;

struct SecurityAddon;

impl Modify for SecurityAddon {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        let components = openapi.components.get_or_insert_with(Default::default);
        components.add_security_scheme(
            "bearer",
            SecurityScheme::Http(HttpBuilder::new().scheme(HttpAuthScheme::Bearer).build()),
        );
    }
}

/// All the routes, nested under `/api`. With a `state` the authentication layer
/// is installed; without one (to just extract the spec) it is left out.
fn api_routes(state: Option<&AppState>) -> OpenApiRouter<AppState> {
    let mut protected = OpenApiRouter::new()
        .routes(routes!(list_servers, create_server))
        .routes(routes!(get_server, update_server, delete_server))
        .routes(routes!(start_server))
        .routes(routes!(stop_server))
        .routes(routes!(restart_server))
        .routes(routes!(kill_server))
        .routes(routes!(reinstall_server))
        .routes(routes!(server_updates))
        .routes(routes!(get_players, player_action))
        .routes(routes!(update_server_jar))
        .routes(routes!(send_command))
        .routes(routes!(get_properties, patch_properties, put_properties))
        .routes(routes!(get_logs))
        .routes(routes!(console_ws))
        .routes(routes!(list_versions))
        .routes(routes!(list_java))
        .routes(routes!(install_java))
        .routes(routes!(system_info))
        .routes(routes!(get_proxy_settings, put_proxy_settings));
    if let Some(state) = state {
        protected = protected.layer(middleware::from_fn_with_state(state.clone(), auth));
    }
    // Merged after the layer: stays public.
    let api = protected
        .merge(OpenApiRouter::new().routes(routes!(health)))
        .fallback(api_not_found);
    OpenApiRouter::with_openapi(ApiDoc::openapi()).nest("/api", api)
}

pub fn openapi() -> utoipa::openapi::OpenApi {
    api_routes(None).split_for_parts().1
}

pub fn router(state: AppState) -> Router {
    let (api, _) = api_routes(Some(&state)).split_for_parts();
    api.fallback(web::static_handler).with_state(state)
}

// ------------------------------------------------------------------ errors

pub struct ApiError(StatusCode, String);

/// Body of every error response.
#[derive(Serialize, ToSchema)]
struct ErrorBody {
    error: String,
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(ErrorBody { error: self.1 })).into_response()
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(e: anyhow::Error) -> Self {
        ApiError(StatusCode::BAD_REQUEST, format!("{e:#}"))
    }
}

type ApiResult<T> = Result<T, ApiError>;

fn find(s: &AppState, name: &str) -> ApiResult<Arc<Instance>> {
    s.mgr
        .get(name)
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, format!("no server named '{name}'")))
}

async fn api_not_found() -> ApiError {
    ApiError(StatusCode::NOT_FOUND, "no such endpoint".into())
}

// -------------------------------------------------------------------- auth

async fn auth(State(s): State<AppState>, req: Request, next: Next) -> Response {
    let from_header = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::to_string);
    let from_query = req
        .uri()
        .query()
        .and_then(|q| q.split('&').find_map(|kv| kv.strip_prefix("token=")))
        .map(str::to_string);
    let ok = from_header
        .or(from_query)
        .is_some_and(|t| constant_time_eq(t.as_bytes(), s.token.as_bytes()));
    if !ok {
        return ApiError(StatusCode::UNAUTHORIZED, "missing or invalid token".into()).into_response();
    }
    next.run(req).await
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

// ---------------------------------------------------------------- handlers

#[derive(Serialize, ToSchema)]
struct Health {
    ok: bool,
    version: String,
}

/// Liveness probe; the only route that needs no token.
#[utoipa::path(get, path = "/health", security(()), responses((status = 200, body = Health)))]
async fn health() -> Json<Health> {
    Json(Health { ok: true, version: env!("CARGO_PKG_VERSION").into() })
}

/// List all servers.
#[utoipa::path(get, path = "/servers", responses((status = 200, body = Vec<ServerInfo>)))]
async fn list_servers(State(s): State<AppState>) -> Json<Vec<ServerInfo>> {
    Json(s.mgr.list().iter().map(|i| i.info()).collect())
}

/// Create a server and install it in the background.
#[utoipa::path(
    post, path = "/servers", request_body = CreateRequest,
    responses((status = 201, body = ServerInfo), (status = "default", description = "Error", body = ErrorBody))
)]
async fn create_server(State(s): State<AppState>, Json(req): Json<CreateRequest>) -> ApiResult<(StatusCode, Json<ServerInfo>)> {
    let inst = s.mgr.create(req).await?;
    Ok((StatusCode::CREATED, Json(inst.info())))
}

/// Details and live status of one server.
#[utoipa::path(
    get, path = "/servers/{name}", params(("name" = String, Path, description = "Server name")),
    responses((status = 200, body = ServerInfo), (status = "default", description = "Error", body = ErrorBody))
)]
async fn get_server(State(s): State<AppState>, Path(name): Path<String>) -> ApiResult<Json<ServerInfo>> {
    Ok(Json(find(&s, &name)?.info()))
}

/// Change a server's settings.
#[utoipa::path(
    patch, path = "/servers/{name}", params(("name" = String, Path, description = "Server name")), request_body = UpdateRequest,
    responses((status = 200, body = ServerInfo), (status = "default", description = "Error", body = ErrorBody))
)]
async fn update_server(
    State(s): State<AppState>,
    Path(name): Path<String>,
    Json(req): Json<UpdateRequest>,
) -> ApiResult<Json<ServerInfo>> {
    find(&s, &name)?;
    Ok(Json(s.mgr.update(&name, req).await?.info()))
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct DeleteParams {
    /// Also delete the server directory (worlds included).
    #[serde(default)]
    delete_files: bool,
}

/// Remove a server.
#[utoipa::path(
    delete, path = "/servers/{name}", params(("name" = String, Path, description = "Server name"), DeleteParams),
    responses((status = 204, description = "Deleted"), (status = "default", description = "Error", body = ErrorBody))
)]
async fn delete_server(
    State(s): State<AppState>,
    Path(name): Path<String>,
    Query(p): Query<DeleteParams>,
) -> ApiResult<StatusCode> {
    find(&s, &name)?;
    s.mgr.remove(&name, p.delete_files).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct WaitParams {
    /// `false`: return immediately and let the operation run in the background
    /// (the dashboard polls status instead of holding a request open).
    wait: Option<bool>,
}

#[derive(Clone, Copy)]
enum Action {
    Start,
    Stop,
    Restart,
}

async fn lifecycle(s: AppState, name: String, p: WaitParams, action: Action) -> ApiResult<Json<ServerInfo>> {
    let inst = find(&s, &name)?;
    let run = {
        let inst = inst.clone();
        async move {
            match action {
                Action::Start => inst.start().await,
                Action::Stop => inst.stop().await,
                Action::Restart => inst.restart().await,
            }
        }
    };
    if p.wait.unwrap_or(true) {
        run.await?;
    } else {
        tokio::spawn(run);
        // Give fast transitions (e.g. -> starting) a moment to show up.
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    }
    Ok(Json(inst.info()))
}

/// Start the server.
#[utoipa::path(
    post, path = "/servers/{name}/start", params(("name" = String, Path, description = "Server name"), WaitParams),
    responses((status = 200, body = ServerInfo), (status = "default", description = "Error", body = ErrorBody))
)]
async fn start_server(State(s): State<AppState>, Path(name): Path<String>, Query(p): Query<WaitParams>) -> ApiResult<Json<ServerInfo>> {
    lifecycle(s, name, p, Action::Start).await
}
/// Stop gracefully (killed after the stop timeout) the server.
#[utoipa::path(
    post, path = "/servers/{name}/stop", params(("name" = String, Path, description = "Server name"), WaitParams),
    responses((status = 200, body = ServerInfo), (status = "default", description = "Error", body = ErrorBody))
)]
async fn stop_server(State(s): State<AppState>, Path(name): Path<String>, Query(p): Query<WaitParams>) -> ApiResult<Json<ServerInfo>> {
    lifecycle(s, name, p, Action::Stop).await
}
/// Restart the server.
#[utoipa::path(
    post, path = "/servers/{name}/restart", params(("name" = String, Path, description = "Server name"), WaitParams),
    responses((status = 200, body = ServerInfo), (status = "default", description = "Error", body = ErrorBody))
)]
async fn restart_server(State(s): State<AppState>, Path(name): Path<String>, Query(p): Query<WaitParams>) -> ApiResult<Json<ServerInfo>> {
    lifecycle(s, name, p, Action::Restart).await
}

/// Kill the process immediately.
#[utoipa::path(
    post, path = "/servers/{name}/kill", params(("name" = String, Path, description = "Server name")),
    responses((status = 200, body = ServerInfo), (status = "default", description = "Error", body = ErrorBody))
)]
async fn kill_server(State(s): State<AppState>, Path(name): Path<String>) -> ApiResult<Json<ServerInfo>> {
    let inst = find(&s, &name)?;
    inst.kill().await?;
    Ok(Json(inst.info()))
}

/// Download and install the server jar again, in the background.
#[utoipa::path(
    post, path = "/servers/{name}/reinstall", params(("name" = String, Path, description = "Server name")),
    responses((status = 200, body = ServerInfo), (status = "default", description = "Error", body = ErrorBody))
)]
async fn reinstall_server(State(s): State<AppState>, Path(name): Path<String>) -> ApiResult<Json<ServerInfo>> {
    let inst = find(&s, &name)?;
    let bg = inst.clone();
    tokio::spawn(async move { bg.install(None).await });
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    Ok(Json(inst.info()))
}

/// What the server could be updated to (looks up the newest builds and versions).
#[utoipa::path(
    get, path = "/servers/{name}/updates", params(("name" = String, Path, description = "Server name")),
    responses((status = 200, body = UpdateInfo), (status = "default", description = "Error", body = ErrorBody))
)]
async fn server_updates(State(s): State<AppState>, Path(name): Path<String>) -> ApiResult<Json<UpdateInfo>> {
    find(&s, &name)?;
    Ok(Json(s.mgr.updates(&name).await?))
}

#[derive(Deserialize, ToSchema)]
struct UpdateBody {
    /// Minecraft version to switch to; omitted: the newest build of the current one.
    version: Option<String>,
}

/// Install the newest build (of the current or another Minecraft version) in
/// the background. A running server is stopped first and started again after.
#[utoipa::path(
    post, path = "/servers/{name}/update", params(("name" = String, Path, description = "Server name")), request_body = UpdateBody,
    responses((status = 200, body = ServerInfo), (status = "default", description = "Error", body = ErrorBody))
)]
async fn update_server_jar(
    State(s): State<AppState>,
    Path(name): Path<String>,
    Json(body): Json<UpdateBody>,
) -> ApiResult<Json<ServerInfo>> {
    find(&s, &name)?;
    let inst = s.mgr.start_update(&name, body.version).await?;
    // Give the stop/install a moment to show up in the status.
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    Ok(Json(inst.info()))
}

/// Whitelist, operators, bans and who is online.
#[utoipa::path(
    get, path = "/servers/{name}/players", params(("name" = String, Path, description = "Server name")),
    responses((status = 200, body = PlayersView), (status = "default", description = "Error", body = ErrorBody))
)]
async fn get_players(State(s): State<AppState>, Path(name): Path<String>) -> ApiResult<Json<PlayersView>> {
    find(&s, &name)?;
    Ok(Json(s.mgr.players(&name)?))
}

/// Change the whitelist, operators or bans, or kick a player. Running servers
/// get the console command (applied at once); stopped servers get their files
/// edited (applied on the next start). Returns the updated lists.
#[utoipa::path(
    post, path = "/servers/{name}/players", params(("name" = String, Path, description = "Server name")), request_body = PlayerAction,
    responses((status = 200, body = PlayersView), (status = "default", description = "Error", body = ErrorBody))
)]
async fn player_action(
    State(s): State<AppState>,
    Path(name): Path<String>,
    Json(action): Json<PlayerAction>,
) -> ApiResult<Json<PlayersView>> {
    find(&s, &name)?;
    Ok(Json(s.mgr.player_action(&name, action).await?))
}

#[derive(Deserialize, ToSchema)]
struct CommandBody {
    command: String,
}

/// Send a console command to the running server.
#[utoipa::path(
    post, path = "/servers/{name}/command", params(("name" = String, Path, description = "Server name")), request_body = CommandBody,
    responses((status = 204, description = "Sent"), (status = "default", description = "Error", body = ErrorBody))
)]
async fn send_command(
    State(s): State<AppState>,
    Path(name): Path<String>,
    Json(body): Json<CommandBody>,
) -> ApiResult<StatusCode> {
    find(&s, &name)?.send_command(&body.command).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Read server.properties.
#[utoipa::path(
    get, path = "/servers/{name}/properties", params(("name" = String, Path, description = "Server name")),
    responses((status = 200, body = PropertiesView), (status = "default", description = "Error", body = ErrorBody))
)]
async fn get_properties(State(s): State<AppState>, Path(name): Path<String>) -> ApiResult<Json<PropertiesView>> {
    find(&s, &name)?;
    Ok(Json(s.mgr.properties(&name)?))
}

#[derive(Deserialize, ToSchema)]
struct PropertiesPatch {
    #[serde(default)]
    set: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    remove: Vec<String>,
}

/// Change some keys, preserving the rest of the file (comments, order).
#[utoipa::path(
    patch, path = "/servers/{name}/properties", params(("name" = String, Path, description = "Server name")), request_body = PropertiesPatch,
    responses((status = 200, body = PropertiesView), (status = "default", description = "Error", body = ErrorBody))
)]
async fn patch_properties(
    State(s): State<AppState>,
    Path(name): Path<String>,
    Json(body): Json<PropertiesPatch>,
) -> ApiResult<Json<PropertiesView>> {
    find(&s, &name)?;
    let edit = PropertiesEdit::Patch { set: body.set, remove: body.remove };
    Ok(Json(s.mgr.edit_properties(&name, edit).await?))
}

#[derive(Deserialize, ToSchema)]
struct PropertiesRaw {
    raw: String,
}

/// Replace the whole file.
#[utoipa::path(
    put, path = "/servers/{name}/properties", params(("name" = String, Path, description = "Server name")), request_body = PropertiesRaw,
    responses((status = 200, body = PropertiesView), (status = "default", description = "Error", body = ErrorBody))
)]
async fn put_properties(
    State(s): State<AppState>,
    Path(name): Path<String>,
    Json(body): Json<PropertiesRaw>,
) -> ApiResult<Json<PropertiesView>> {
    find(&s, &name)?;
    if body.raw.len() > 256 * 1024 {
        return Err(ApiError(StatusCode::PAYLOAD_TOO_LARGE, "server.properties is too large".into()));
    }
    Ok(Json(s.mgr.edit_properties(&name, PropertiesEdit::Raw(body.raw)).await?))
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct LogParams {
    /// Number of most recent lines (default 200, max 2000). Ignored with `after`.
    tail: Option<usize>,
    /// Only lines with a `seq` greater than this.
    after: Option<u64>,
}

/// Recent console lines.
#[utoipa::path(
    get, path = "/servers/{name}/logs", params(("name" = String, Path, description = "Server name"), LogParams),
    responses((status = 200, body = Vec<LogLine>), (status = "default", description = "Error", body = ErrorBody))
)]
async fn get_logs(State(s): State<AppState>, Path(name): Path<String>, Query(p): Query<LogParams>) -> ApiResult<Json<Vec<LogLine>>> {
    let inst = find(&s, &name)?;
    Ok(Json(match p.after {
        Some(seq) => inst.logs_after(seq, 1000),
        None => inst.tail(p.tail.unwrap_or(200).min(2000)),
    }))
}

/// Console over a WebSocket (browsers pass the token as `?token=`). The server
/// sends the backlog, then live lines, as text frames holding a `LogLine` JSON
/// object. Each text frame the client sends is run as a console command.
#[utoipa::path(
    get, path = "/servers/{name}/console", params(("name" = String, Path, description = "Server name")),
    responses((status = 101, description = "WebSocket upgrade"), (status = "default", description = "Error", body = ErrorBody))
)]
async fn console_ws(State(s): State<AppState>, Path(name): Path<String>, ws: WebSocketUpgrade) -> ApiResult<Response> {
    let inst = find(&s, &name)?;
    Ok(ws.on_upgrade(move |socket| console_session(socket, inst)))
}

/// Backlog first, then live lines; text frames from the client are commands.
async fn console_session(socket: WebSocket, inst: Arc<Instance>) {
    let (mut tx, mut rx) = socket.split();
    // Subscribe before snapshotting so no line falls between the two.
    let mut live = inst.subscribe();
    let mut last_seq = 0;
    for line in inst.tail(500) {
        last_seq = line.seq;
        if tx.send(to_msg(&line)).await.is_err() {
            return;
        }
    }
    loop {
        tokio::select! {
            msg = live.recv() => match msg {
                Ok(line) => {
                    if line.seq <= last_seq { continue; }
                    last_seq = line.seq;
                    if tx.send(to_msg(&line)).await.is_err() { break; }
                }
                Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => break,
            },
            incoming = rx.next() => match incoming {
                Some(Ok(Message::Text(cmd))) => {
                    if let Err(e) = inst.send_command(cmd.as_str()).await {
                        let err = LogLine { seq: 0, ts: chrono::Utc::now().timestamp_millis(), stream: Stream::Sys, text: format!("error: {e:#}") };
                        if tx.send(to_msg(&err)).await.is_err() { break; }
                    }
                }
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                Some(Ok(_)) => {}
            }
        }
    }
}

fn to_msg(line: &LogLine) -> Message {
    Message::Text(serde_json::to_string(line).unwrap_or_default().into())
}

/// Installable versions for a kind (`vanilla`, `paper`, `fabric`), newest first.
#[utoipa::path(
    get, path = "/versions/{kind}", params(("kind" = String, Path, description = "Server kind")),
    responses((status = 200, body = Vec<String>), (status = "default", description = "Error", body = ErrorBody))
)]
async fn list_versions(State(s): State<AppState>, Path(kind): Path<String>) -> ApiResult<Json<Vec<String>>> {
    let kind: ServerKind = kind.parse()?;
    Ok(Json(s.mgr.ctx.providers.versions(kind).await?))
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct JavaListParams {
    /// Rescan instead of using the cached list.
    #[serde(default)]
    refresh: bool,
}

/// Java runtimes found on this machine.
#[utoipa::path(get, path = "/java", params(JavaListParams), responses((status = 200, body = Vec<JavaRuntime>)))]
async fn list_java(State(s): State<AppState>, Query(p): Query<JavaListParams>) -> Json<Vec<JavaRuntime>> {
    Json(s.mgr.ctx.java.list(p.refresh).await)
}

#[derive(Deserialize, ToSchema)]
struct JavaInstallBody {
    major: u32,
}

/// Download a Java runtime managed by mcsd.
#[utoipa::path(
    post, path = "/java/install", request_body = JavaInstallBody,
    responses((status = 200, body = JavaRuntime), (status = "default", description = "Error", body = ErrorBody))
)]
async fn install_java(State(s): State<AppState>, Json(body): Json<JavaInstallBody>) -> ApiResult<Json<JavaRuntime>> {
    let rt = s
        .mgr
        .ctx
        .java
        .install(body.major, &|m| tracing::info!("{m}"))
        .await?;
    Ok(Json(rt))
}

#[derive(Serialize, ToSchema)]
struct SystemInfo {
    version: String,
    os: String,
    arch: String,
    data_dir: String,
    cpus: usize,
    total_memory_bytes: u64,
    available_memory_bytes: u64,
    /// The Minecraft proxy (`[proxy]` in config.toml).
    proxy: ProxyConfig,
}

/// The machine the daemon runs on.
#[utoipa::path(get, path = "/system", responses((status = 200, body = SystemInfo)))]
async fn system_info(State(s): State<AppState>) -> Json<SystemInfo> {
    let (total, available) = match sysinfo::System::new() {
        Ok(mut sys) => {
            sys.refresh_memory();
            (sys.total_memory(), sys.available_memory())
        }
        Err(_) => (0, 0),
    };
    Json(SystemInfo {
        version: env!("CARGO_PKG_VERSION").into(),
        os: std::env::consts::OS.into(),
        arch: std::env::consts::ARCH.into(),
        data_dir: s.mgr.ctx.paths.root.display().to_string(),
        cpus: std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1),
        total_memory_bytes: total,
        available_memory_bytes: available,
        proxy: s.mgr.ctx.proxy_config(),
    })
}

/// The Minecraft proxy's settings and state.
#[utoipa::path(get, path = "/settings/proxy", responses((status = 200, body = ProxyStatus)))]
async fn get_proxy_settings(State(s): State<AppState>) -> Json<ProxyStatus> {
    Json(s.proxy.status().await)
}

/// Change the proxy's settings: applied right away and saved to config.toml.
#[utoipa::path(
    put, path = "/settings/proxy", request_body = ProxyConfig,
    responses((status = 200, body = ProxyStatus), (status = "default", description = "Error", body = ErrorBody))
)]
async fn put_proxy_settings(State(s): State<AppState>, Json(cfg): Json<ProxyConfig>) -> ApiResult<Json<ProxyStatus>> {
    Ok(Json(s.proxy.apply(cfg).await?))
}

#[cfg(test)]
mod tests {
    /// `web/openapi.json` (and the TypeScript types generated from it) must
    /// match the handlers. Fix with `just api`.
    #[test]
    fn openapi_is_up_to_date() {
        let current = format!("{}\n", super::openapi().to_pretty_json().unwrap());
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/openapi.json");
        let committed = std::fs::read_to_string(&path).unwrap_or_default().replace("\r\n", "\n");
        assert!(
            committed == current,
            "web/openapi.json is out of date with the API: run `just api` and commit the result"
        );
    }
}
