use std::{collections::BTreeMap, sync::Arc};

use axum::{
    Extension, Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, HeaderName, HeaderValue, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use svod_kernel::{
    AppState,
    authz::caps,
    domain::access::AuthUser,
    error::{ApiResult, AppError},
    plugin::{Plugin, PluginDep, PluginManifest},
    session::CurrentUser,
};
use svod_plugin_host::{Connection, GraphqlExecutor, Registry};
use svod_plugin_rbac::PermissionSet;
use utoipa::{OpenApi, ToSchema};
use uuid::Uuid;

const UI_ACTION: &str = "plugin.ui";
const GRAPHQL: &str = "plugin.ui.graphql";
const BRIDGE: &str = include_str!("bridge.js");
const FRAME_CSP: &str = concat!(
    "sandbox allow-scripts; default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline' data:; ",
    "img-src data:; form-action 'none'; base-uri 'none'; frame-ancestors 'self'"
);

type Dictionary = fn(&AppState, &HeaderMap, &Connection) -> BTreeMap<String, String>;

#[derive(Clone, Copy)]
pub struct PluginHostUi {
    css: &'static str,
    dictionary: Option<Dictionary>,
}

impl PluginHostUi {
    pub fn new(project_css: &'static str) -> Self {
        Self {
            css: project_css,
            dictionary: None,
        }
    }

    pub fn with_dictionary(mut self, dictionary: Dictionary) -> Self {
        self.dictionary = Some(dictionary);
        self
    }
}

impl Plugin for PluginHostUi {
    fn permissions(&self) -> &'static [svod_kernel::plugin::Permission] {
        use svod_kernel::plugin::Permission;
        const ACTIONS: &[Permission] = &[
            Permission::new(UI_ACTION, "Open the connection interface"),
            Permission::new(
                GRAPHQL,
                "Run GraphQL as the viewer from this connection interface",
            ),
        ];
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
            .route("/ui/connections/{id}/invoke", post(invoke))
            .route("/ui/connections/{id}/graphql", post(ui_graphql))
            .route("/ui/connections/{id}/commands/{name}", post(ui_command))
            .layer(middleware::from_fn(response_headers))
            .layer(Extension(*self))
    }

    fn openapi(&self) -> Option<utoipa::openapi::OpenApi> {
        Some(Api::openapi())
    }
}

#[derive(OpenApi)]
#[openapi(
    paths(
        shell,
        stylesheet,
        shell_script,
        connections,
        document,
        run_query,
        invoke,
        ui_graphql,
        ui_command
    ),
    components(schemas(
        UiConnection,
        UiCatalog,
        QueryRequest,
        UiRequest,
        UiOperation,
        UiGraphql,
        UiCommand
    ))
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
    (status = 200, description = "Plugin UI and sign-in shell", body = String, content_type = "text/html",
        headers(("Cache-Control" = String), ("Content-Security-Policy" = String),
            ("Referrer-Policy" = String), ("Cross-Origin-Opener-Policy" = String), ("X-Content-Type-Options" = String)))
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
    (status = 200, description = "Project stylesheet", body = String, content_type = "text/css",
        headers(("Cache-Control" = String), ("X-Content-Type-Options" = String)))
))]
async fn stylesheet(Extension(ui): Extension<PluginHostUi>) -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "text/css; charset=utf-8")], ui.css)
}

#[utoipa::path(get, path = "/api/v1/ui/shell.js", tag = "Plugin UI", responses(
    (status = 200, description = "Host shell client", body = String, content_type = "text/javascript",
        headers(("Cache-Control" = String), ("X-Content-Type-Options" = String)))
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
    user: &AuthUser,
) -> BTreeMap<String, bool> {
    let mut keys: BTreeMap<_, _> = connection
        .permissions
        .iter()
        .map(|p| p.key.as_str())
        .chain([
            UI_ACTION,
            GRAPHQL,
            "queries.execute",
            "commands.execute",
            "events.subscribe",
        ])
        .map(|key| (key.to_owned(), access.allows(key, &connection.id)))
        .collect();
    keys.insert("plugin.ui.settings".into(), user.can(caps::ADMIN));
    keys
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
    (status = 200, description = "Active connections with permitted plugin UIs", body = UiCatalog,
        headers(("Cache-Control" = String), ("X-Content-Type-Options" = String))),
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
            && connection.embedded_ui().is_some()
        {
            connections.push(UiConnection {
                id: connection.id.clone(),
                package: connection.package.clone(),
                version: connection.version.clone(),
                permissions: permission_map(connection, &access, &user),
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
            .map_err(|_| AppError::BadRequest("invalid registry version".into()))
    }
}

#[utoipa::path(get, path = "/api/v1/ui/connections/{id}/document", tag = "Plugin UI",
    params(("id" = String, Path, description = "Connection ID"), Revision),
    responses(
        (status = 200, description = "Plugin document with project CSS and a sandbox policy", body = String, content_type = "text/html",
            headers(("Cache-Control" = String), ("Content-Security-Policy" = String),
                ("Referrer-Policy" = String), ("X-Content-Type-Options" = String))),
        (status = 400, description = "Invalid revision",
            content((String = "text/plain"), (svod_kernel::error::ErrorBody = "application/json"))),
        (status = 401, description = "Sign-in required"),
        (status = 403, description = "Plugin UI access denied"),
        (status = 404, description = "No UI for this connection"),
        (status = 409, description = "Registry revision changed")
    )
)]
async fn document(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Extension(ui): Extension<PluginHostUi>,
    Path(id): Path<String>,
    Query(revision): Query<Revision>,
    headers: HeaderMap,
) -> ApiResult<impl IntoResponse> {
    if user.uid().is_empty() || user.is_guest() {
        return Err(AppError::Unauthorized);
    }
    let revision = revision.number()?;
    let access = PermissionSet::load(&state, &user).await?;
    let (registry, connection) = active_ui(&state, &access, &id, revision).await?;
    let html = connection.embedded_ui().ok_or(AppError::NotFound)?;
    let messages = ui
        .dictionary
        .map(|load| load(&state, &headers, &connection))
        .unwrap_or_default();
    let context = serde_json::to_vec(&json!({
        "package": connection.package, "version": connection.version,
        "protocol": svod_plugin_host::PROTOCOL_VERSION, "sdk": svod_plugin_host::UI_SDK_VERSION,
        "fingerprint": connection.ui_fingerprint(),
        "permissions": permission_map(&connection, &access, &user), "messages": messages,
    }))
    .map_err(svod_kernel::storage::internal)?;
    registry.snapshot().check_revision(revision)?;
    // Neither translations nor plugin identifiers can terminate the script tag.
    let mut document = String::with_capacity(
        html.len() + (ui.css.len() + context.len()).div_ceil(3) * 4 + BRIDGE.len() + 256,
    );
    document.push_str(concat!(
        "<!doctype html><meta charset=\"utf-8\">",
        "<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">",
        "<link rel=\"stylesheet\" href=\"data:text/css;charset=utf-8;base64,"
    ));
    STANDARD.encode_string(ui.css, &mut document);
    document.push_str("\"><script data-context=\"");
    STANDARD.encode_string(context, &mut document);
    document.push_str("\">");
    document.push_str(BRIDGE);
    document.push_str("</script>");
    document.push_str(html);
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
    #[schema(value_type = std::collections::BTreeMap<String, Value>)]
    args: Value,
}

#[utoipa::path(post, path = "/api/v1/ui/connections/{id}/query", tag = "Plugin UI",
    params(("id" = String, Path, description = "Connection ID")),
    request_body = QueryRequest,
    responses(
        (status = 200, description = "Query result rows", body = Vec<Value>,
            headers(("Cache-Control" = String), ("X-Content-Type-Options" = String))),
        (status = 400, description = "Invalid revision, query arguments or malformed JSON",
            content((String = "text/plain"), (svod_kernel::error::ErrorBody = "application/json"))),
        (status = 401, description = "Sign-in required"),
        (status = 403, description = "Plugin UI or query access denied"),
        (status = 404, description = "Plugin UI or query not found"),
        (status = 409, description = "User or registry revision changed"),
        (status = 413, body = String, content_type = "text/plain"),
        (status = 415, body = String, content_type = "text/plain"),
        (status = 422, body = String, content_type = "text/plain"),
        (status = 502, description = "Plugin request failed")
    )
)]
async fn run_query(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(id): Path<String>,
    Json(request): Json<QueryRequest>,
) -> ApiResult<Json<Vec<Value>>> {
    let viewer = Viewer::open(&state, &user, &id, request.uid, request.revision).await?;
    let query = viewer
        .connection
        .queries
        .iter()
        .find(|query| query.name == request.name && query.variant == request.variant)
        .ok_or(AppError::NotFound)?;
    let rows = viewer
        .connection
        .call(&state, &user, query, request.args)
        .await?;
    viewer.finish(&state, &user, rows).await
}

async fn active_ui(
    state: &AppState,
    access: &PermissionSet,
    id: &str,
    revision: u64,
) -> ApiResult<(Arc<Registry>, Arc<Connection>)> {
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
    if connection.embedded_ui().is_none() {
        return Err(AppError::NotFound);
    }
    registry.ensure_current(&connection).await?;
    Ok((registry, connection))
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
struct UiRequest {
    uid: String,
    revision: String,
    operation: UiOperation,
}

#[derive(Deserialize, ToSchema)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum UiOperation {
    Submit {
        name: String,
        variant: String,
        args: Value,
    },
    Cancel {
        id: Uuid,
    },
    Settings,
    Update {
        revision: Uuid,
        values: BTreeMap<String, Value>,
    },
    Events {
        topic: String,
        version: u32,
    },
    Navigate {
        target: String,
    },
    Notify,
}

struct Viewer {
    access: PermissionSet,
    registry: Arc<Registry>,
    revision: u64,
    connection: Arc<Connection>,
}

impl Viewer {
    async fn open(
        state: &AppState,
        user: &AuthUser,
        id: &str,
        uid: String,
        revision: String,
    ) -> ApiResult<Self> {
        if user.uid().is_empty() || user.is_guest() {
            return Err(AppError::Unauthorized);
        }
        if user.uid != uid {
            return Err(AppError::Conflict("User changed".into()));
        }
        let access = PermissionSet::load(state, user).await?;
        let revision = Revision { revision }.number()?;
        let (registry, connection) = active_ui(state, &access, id, revision).await?;
        Ok(Self {
            access,
            registry,
            revision,
            connection,
        })
    }

    async fn finish<T>(&self, state: &AppState, user: &AuthUser, result: T) -> ApiResult<Json<T>> {
        let current = PermissionSet::load(state, user).await?;
        if current.effective_grants() != self.access.effective_grants()
            || !current.allows(UI_ACTION, &self.connection.id)
            || !current.allows_all(&self.connection.ui_permissions, &self.connection.id)
        {
            return Err(AppError::Forbidden);
        }
        self.registry.ensure_current(&self.connection).await?;
        self.registry.snapshot().check_revision(self.revision)?;
        Ok(Json(result))
    }
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
struct UiCommand {
    uid: String,
    revision: String,
    payload: Value,
}

#[utoipa::path(post, path="/api/v1/ui/connections/{id}/commands/{name}", operation_id="commandPluginUi", tag="Plugin UI",
    params(("id"=String, Path),("name"=String, Path)), request_body=UiCommand,
    responses((status=200,description="Validated package command result",body=Value,content_type="application/json"),
        (status=400),(status=401),(status=403),(status=404),(status=409),
        (status=413,body=String,content_type="text/plain"),(status=415,body=String,content_type="text/plain"),
        (status=422,body=String,content_type="text/plain"),
        (status=429,body=svod_kernel::error::ErrorBody,headers(("Retry-After"=u32))),
        (status=500),(status=502),(status=503)))]
async fn ui_command(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path((id, name)): Path<(String, String)>,
    Json(request): Json<UiCommand>,
) -> ApiResult<Json<Value>> {
    let viewer = Viewer::open(&state, &user, &id, request.uid, request.revision).await?;
    let result = Box::pin(viewer.connection.execute_command(
        &state,
        &user,
        &name,
        &request.payload,
    ))
    .await?;
    viewer.finish(&state, &user, result).await
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct UiGraphql {
    uid: String,
    revision: String,
    query: String,
    operation_name: Option<String>,
    variables: Option<BTreeMap<String, Value>>,
}

#[utoipa::path(post, path="/api/v1/ui/connections/{id}/graphql", operation_id="graphqlPluginUi", tag="Plugin UI",
    params(("id"=String, Path)), request_body=UiGraphql,
    responses((status=200,description="GraphQL response",body=Object),
        (status=400),(status=401),(status=403),(status=404),(status=409),
        (status=413,body=String,content_type="text/plain"),(status=415,body=String,content_type="text/plain"),
        (status=422,body=String,content_type="text/plain"),
        (status=429,body=svod_kernel::error::ErrorBody,headers(("Retry-After"=u32))),
        (status=500),(status=502),(status=503)))]
async fn ui_graphql(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(id): Path<String>,
    Json(request): Json<UiGraphql>,
) -> ApiResult<Json<Value>> {
    let viewer = Viewer::open(&state, &user, &id, request.uid, request.revision).await?;
    if !viewer.access.allows(GRAPHQL, &id) {
        return Err(AppError::Forbidden);
    }
    let body = json!({
        "query":request.query,"operationName":request.operation_name,"variables":request.variables
    });
    let result = state
        .get::<dyn GraphqlExecutor>()
        .ok_or(AppError::NotFound)?
        .execute(&state, &user, body, false)
        .await?;
    viewer.finish(&state, &user, result).await
}

#[utoipa::path(post, path="/api/v1/ui/connections/{id}/invoke", operation_id="invokePluginUi", tag="Plugin UI",
    params(("id"=String, Path)), request_body=UiRequest,
    responses((status=200,description="Result of a viewer-authorized operation",body=Value,content_type="application/json"),
        (status=400),(status=401),(status=403),(status=404),(status=409),
        (status=413,body=String,content_type="text/plain"),(status=415,body=String,content_type="text/plain"),
        (status=422,body=String,content_type="text/plain"),
        (status=429,body=svod_kernel::error::ErrorBody,headers(("Retry-After"=u32))),
        (status=500),(status=502),(status=503)))]
async fn invoke(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(id): Path<String>,
    Json(request): Json<UiRequest>,
) -> ApiResult<Json<Value>> {
    let viewer = Viewer::open(&state, &user, &id, request.uid, request.revision).await?;
    let connection = &viewer.connection;
    let result = match request.operation {
        UiOperation::Submit {
            name,
            variant,
            args,
        } => {
            let query = connection
                .queries
                .iter()
                .find(|q| q.publish && q.name == name && q.variant == variant)
                .ok_or(AppError::NotFound)?;
            let job = connection
                .submit_query(&state, &user, query, args, viewer.revision)
                .await?;
            json!({"id": job})
        }
        UiOperation::Cancel { id } => {
            connection.cancel_query(&state, &user, id).await?;
            Value::Null
        }
        UiOperation::Settings => connection.public_settings(&user)?,
        UiOperation::Update { revision, values } => {
            // A successful patch deliberately invalidates the opening registry revision.
            let next = connection
                .update_settings(&state, &user, revision, values)
                .await?;
            return Ok(Json(json!(next)));
        }
        UiOperation::Events { topic, version } => {
            if !viewer.access.allows("events.subscribe", &id) {
                return Err(AppError::Forbidden);
            }
            if !connection.publishes_event(&topic, version) {
                return Err(AppError::NotFound);
            }
            json!(connection.instance)
        }
        UiOperation::Navigate { target } => {
            active_ui(&state, &viewer.access, &target, viewer.revision).await?;
            Value::Null
        }
        UiOperation::Notify => Value::Null,
    };
    viewer.finish(&state, &user, result).await
}

#[cfg(test)]
mod tests;
