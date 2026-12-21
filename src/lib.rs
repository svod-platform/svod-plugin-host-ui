use std::{io::ErrorKind, path::PathBuf, sync::Arc};

use axum::{
    Extension, Json, Router,
    extract::{Path, Query, State},
    http::{HeaderName, HeaderValue, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use svod_kernel::{
    AppState,
    error::{ApiResult, AppError},
    plugin::{Plugin, PluginDep, PluginManifest},
    session::CurrentUser,
};
use svod_plugin_host::{Connection, Registry};
use svod_plugin_rbac::PermissionSet;
use tokio::io::AsyncReadExt;
use utoipa::{OpenApi, ToSchema};

const UI_ACTION: &str = "plugin.ui";
const MAX_DOCUMENT_BYTES: u64 = 512 * 1024;
const BRIDGE: &str = include_str!("bridge.js");
const FRAME_CSP: &str = concat!(
    "sandbox allow-scripts; default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline' data:; ",
    "img-src data:; form-action 'none'; base-uri 'none'; frame-ancestors 'self'"
);

#[derive(Clone, Copy)]
struct Theme(&'static str);

pub struct PluginHostUi(Theme);

impl PluginHostUi {
    pub fn new(project_css: &'static str) -> Self {
        Self(Theme(project_css))
    }
}

impl Plugin for PluginHostUi {
    fn permissions(&self) -> &'static [svod_kernel::plugin::Permission] {
        use svod_kernel::plugin::Permission;
        const ACTIONS: &[Permission] = &[Permission::new(
            UI_ACTION,
            "Открывать интерфейс подключения",
        )];
        ACTIONS
    }

    fn manifest(&self) -> PluginManifest {
        PluginManifest {
            id: "plugin-host-ui",
            name: "Plugin UI Host",
            version: env!("CARGO_PKG_VERSION"),
            kernel: "^0.4.0",
            deps: &[PluginDep {
                id: "plugin-host",
                version: "^0.1.0",
            }],
            default_enabled: true,
            requires: &["QueryRegistry"],
            provides: &[],
            features: &["plugin-ui"],
        }
    }

    fn routes(&self) -> Router<AppState> {
        Router::new()
            .route("/ui/", get(shell))
            .route("/ui/theme.css", get(stylesheet))
            .route("/ui/shell.js", get(shell_script))
            .route("/ui/connections", get(connections))
            .route("/ui/connections/{id}/document", get(document))
            .route("/ui/connections/{id}/query", post(run_query))
            .layer(middleware::from_fn(response_headers))
            .layer(Extension(self.0))
    }

    fn openapi(&self) -> Option<utoipa::openapi::OpenApi> {
        Some(Api::openapi())
    }
}

#[derive(OpenApi)]
#[openapi(
    paths(shell, stylesheet, shell_script, connections, document, run_query),
    components(schemas(UiConnection, UiCatalog, QueryRequest))
)]
struct Api;

async fn response_headers(request: axum::extract::Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response.headers_mut().insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
}

#[utoipa::path(get, path = "/api/v1/ui/", tag = "Plugin UI", responses(
    (status = 200, description = "Plugin UI and sign-in shell", body = String, content_type = "text/html")
))]
async fn shell() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (
                header::CONTENT_SECURITY_POLICY,
                concat!(
                    "default-src 'none'; script-src 'self'; style-src 'self'; ",
                    "connect-src 'self'; frame-src 'self'; ",
                    "form-action 'none'; base-uri 'none'; frame-ancestors 'none'"
                ),
            ),
            (header::REFERRER_POLICY, "no-referrer"),
            (
                HeaderName::from_static("cross-origin-opener-policy"),
                "same-origin",
            ),
        ],
        include_str!("shell.html"),
    )
}

#[utoipa::path(get, path = "/api/v1/ui/theme.css", tag = "Plugin UI", responses(
    (status = 200, description = "Project stylesheet", body = String, content_type = "text/css")
))]
async fn stylesheet(Extension(theme): Extension<Theme>) -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "text/css; charset=utf-8")], theme.0)
}

#[utoipa::path(get, path = "/api/v1/ui/shell.js", tag = "Plugin UI", responses(
    (status = 200, description = "Host shell client", body = String, content_type = "text/javascript")
))]
async fn shell_script(State(state): State<AppState>) -> ApiResult<impl IntoResponse> {
    let layer = state.get::<dyn svod_kernel::session::SessionLayer>();
    let csrf = serde_json::to_string(&layer.as_ref().and_then(|layer| layer.csrf_transport()))
        .map_err(svod_kernel::storage::internal)?;
    Ok((
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        format!(
            "'use strict';\nconst csrf = {csrf};\n{}",
            include_str!("shell.js")
        ),
    ))
}

fn permission_map(
    connection: &Connection,
    access: &PermissionSet,
) -> std::collections::BTreeMap<String, bool> {
    connection
        .permissions
        .iter()
        .map(|p| (p.key.clone(), access.allows(&p.key, &connection.id)))
        .collect()
}

#[derive(Serialize, ToSchema)]
struct UiConnection {
    id: String,
    package: String,
    version: String,
    permissions: std::collections::BTreeMap<String, bool>,
}

#[derive(Serialize, ToSchema)]
struct UiCatalog {
    uid: String,
    revision: String,
    connections: Vec<UiConnection>,
}

#[utoipa::path(get, path = "/api/v1/ui/connections", tag = "Plugin UI", responses(
    (status = 200, description = "Active connections with permitted plugin UIs", body = UiCatalog),
    (status = 401, description = "Sign-in required")
))]
async fn connections(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
) -> ApiResult<Json<UiCatalog>> {
    if user.uid().is_empty() || user.is_guest() {
        return Err(AppError::Unauthorized);
    }
    let registry = state.require::<Registry>();
    let snapshot = registry.snapshot();
    let mut connections = Vec::new();
    let access = PermissionSet::load(&state, &user).await?;
    for connection in snapshot.connections.values() {
        if access.allows(UI_ACTION, &connection.id)
            && access.allows_all(&connection.ui_permissions, &connection.id)
            && ui_asset(&connection.directory).await?.is_some()
        {
            connections.push(UiConnection {
                id: connection.id.clone(),
                package: connection.package.clone(),
                version: connection.version.clone(),
                permissions: permission_map(connection, &access),
            });
        }
    }
    registry.snapshot().check_revision(snapshot.revision)?;
    Ok(Json(UiCatalog {
        uid: user.uid,
        revision: snapshot.revision.to_string(),
        connections,
    }))
}

#[derive(Deserialize, ToSchema, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
struct Revision {
    /// Decimal registry revision returned by the UI catalog.
    revision: String,
}

impl Revision {
    fn number(&self) -> ApiResult<u64> {
        self.revision
            .parse()
            .map_err(|_| AppError::BadRequest("неверная версия реестра".into()))
    }
}

#[utoipa::path(get, path = "/api/v1/ui/connections/{id}/document", tag = "Plugin UI",
    params(("id" = String, Path, description = "Connection ID"), Revision),
    responses(
        (status = 200, description = "Plugin document with project CSS and a sandbox policy", body = String, content_type = "text/html"),
        (status = 400, description = "Invalid revision"),
        (status = 401, description = "Sign-in required"),
        (status = 403, description = "Plugin UI access denied"),
        (status = 404, description = "No UI for this connection"),
        (status = 409, description = "Registry revision changed")
    )
)]
async fn document(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Extension(theme): Extension<Theme>,
    Path(id): Path<String>,
    Query(revision): Query<Revision>,
) -> ApiResult<impl IntoResponse> {
    let revision = revision.number()?;
    let access = PermissionSet::load(&state, &user).await?;
    let (registry, connection, path) = active_ui(&state, &access, &id, revision).await?;
    let permissions = serde_json::to_string(&permission_map(&connection, &access))
        .map_err(svod_kernel::storage::internal)?;
    let html = read_document(path).await?;
    registry.snapshot().check_revision(revision)?;
    // The response policy also applies when the document is opened outside the host iframe.
    let mut document =
        String::with_capacity(html.len() + theme.0.len().div_ceil(3) * 4 + BRIDGE.len() + 256);
    document.push_str(concat!(
        "<!doctype html><meta charset=\"utf-8\">",
        "<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">",
        "<link rel=\"stylesheet\" href=\"data:text/css;charset=utf-8;base64,"
    ));
    STANDARD.encode_string(theme.0, &mut document);
    document.push_str("\"><script data-permissions=\"");
    STANDARD.encode_string(permissions, &mut document);
    document.push_str("\">");
    document.push_str(BRIDGE);
    document.push_str("</script>");
    document.push_str(&html);
    Ok((
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CONTENT_SECURITY_POLICY, FRAME_CSP),
            (header::REFERRER_POLICY, "no-referrer"),
        ],
        document,
    ))
}

#[derive(Deserialize, ToSchema)]
struct QueryRequest {
    /// Decimal registry revision returned by the UI catalog.
    revision: String,
    /// User identity that opened the frame.
    uid: String,
    name: String,
    variant: String,
    args: Value,
}

#[utoipa::path(post, path = "/api/v1/ui/connections/{id}/query", tag = "Plugin UI",
    params(("id" = String, Path, description = "Connection ID")),
    request_body = QueryRequest,
    responses(
        (status = 200, description = "Query result rows", body = Vec<Value>),
        (status = 400, description = "Invalid revision or query arguments"),
        (status = 401, description = "Sign-in required"),
        (status = 403, description = "Plugin UI or query access denied"),
        (status = 404, description = "Plugin UI or query not found"),
        (status = 409, description = "User or registry revision changed"),
        (status = 502, description = "Plugin request failed")
    )
)]
async fn run_query(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(id): Path<String>,
    Json(request): Json<QueryRequest>,
) -> ApiResult<Json<Vec<Value>>> {
    if user.uid().is_empty() || user.is_guest() {
        return Err(AppError::Unauthorized);
    }
    if request.uid != user.uid {
        return Err(AppError::Conflict("пользователь сменился".into()));
    }
    let revision = Revision {
        revision: request.revision,
    }
    .number()?;
    let access = PermissionSet::load(&state, &user).await?;
    let (registry, connection, _) = active_ui(&state, &access, &id, revision).await?;
    if !access.allows("queries.execute", &id) {
        return Err(AppError::Forbidden);
    }
    let query = connection
        .queries
        .iter()
        .find(|query| query.name == request.name && query.variant == request.variant)
        .ok_or(AppError::NotFound)?;
    registry.snapshot().check_revision(revision)?;
    let result = connection.call(&state, &user, query, request.args).await;
    let current = PermissionSet::load(&state, &user).await?;
    if !current.allows(UI_ACTION, &id)
        || !current.allows_all(&connection.ui_permissions, &id)
        || !current.allows("queries.execute", &id)
        || !current.allows_all(&query.required_permissions, &id)
    {
        return Err(AppError::Forbidden);
    }
    registry.snapshot().check_revision(revision)?;
    result.map(Json)
}

async fn active_ui(
    state: &AppState,
    access: &PermissionSet,
    id: &str,
    revision: u64,
) -> ApiResult<(Arc<Registry>, Arc<Connection>, PathBuf)> {
    if !access.allows(UI_ACTION, id) {
        return Err(AppError::Forbidden);
    }
    let registry = state.require::<Registry>();
    let snapshot = registry.snapshot();
    snapshot.check_revision(revision)?;
    let connection = snapshot
        .connections
        .get(id)
        .ok_or(AppError::NotFound)?
        .clone();
    if !access.allows_all(&connection.ui_permissions, id) {
        return Err(AppError::Forbidden);
    }
    let path = ui_asset(&connection.directory)
        .await?
        .ok_or(AppError::NotFound)?;
    Ok((registry, connection, path))
}

async fn ui_asset(directory: &std::path::Path) -> ApiResult<Option<PathBuf>> {
    let lookup = async {
        let expected = directory.join("ui/index.html");
        let canonical = tokio::fs::canonicalize(&expected).await?;
        if canonical != expected {
            return Ok::<_, std::io::Error>(None);
        }
        let metadata = tokio::fs::metadata(&canonical).await?;
        Ok((metadata.is_file() && metadata.len() <= MAX_DOCUMENT_BYTES).then_some(canonical))
    };
    match lookup.await {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        result => result.map_err(asset_error),
    }
}

async fn read_document(path: PathBuf) -> ApiResult<String> {
    let file = tokio::fs::File::open(path).await.map_err(asset_error)?;
    let mut html = String::new();
    file.take(MAX_DOCUMENT_BYTES + 1)
        .read_to_string(&mut html)
        .await
        .map_err(asset_error)?;
    if html.len() as u64 > MAX_DOCUMENT_BYTES {
        return Err(AppError::NotFound);
    }
    Ok(html)
}

fn asset_error(error: std::io::Error) -> AppError {
    if error.kind() == ErrorKind::NotFound {
        AppError::NotFound
    } else {
        AppError::Internal("не удалось прочитать интерфейс плагина".into())
    }
}

#[cfg(test)]
mod tests;
