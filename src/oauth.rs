//! OAuth discovery, dynamic registration and PKCE follow the Gestalts MCP connector.
use axum::{
    Form, Json, Router,
    extract::{FromRequestParts, Path, Query, RawQuery, State},
    http::{HeaderMap, StatusCode, header, request::Parts},
    response::{IntoResponse, Redirect, Response},
    routing::{delete, get, post},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::Deserialize;
use serde_json::{Value, json};
use subtle::ConstantTimeEq;
use url::Url;

use crate::{
    App, Error, Result, allow,
    auth::{self, Teacher},
    hash, now,
    project::escape,
    token,
};

const SCOPE: &str = "drafts";
const ACCESS_LIFE: i64 = 3600;
const REFRESH_LIFE: i64 = 30 * 86_400;

fn resource(app: &App) -> String {
    format!("{}/mcp", app.teacher)
}

async fn protected_resource(State(app): State<App>) -> Json<Value> {
    Json(json!({
        "resource": resource(&app), "authorization_servers": [app.teacher], "scopes_supported": [SCOPE],
        "bearer_methods_supported": ["header"], "resource_name": "Thia Interaktiv"
    }))
}

async fn metadata(State(app): State<App>) -> Json<Value> {
    let origin = &app.teacher;
    Json(json!({
        "issuer": origin, "authorization_endpoint": format!("{origin}/oauth/authorize"),
        "token_endpoint": format!("{origin}/oauth/token"), "registration_endpoint": format!("{origin}/oauth/register"),
        "response_types_supported": ["code"], "grant_types_supported": ["authorization_code", "refresh_token"],
        "code_challenge_methods_supported": ["S256"], "scopes_supported": [SCOPE],
        "token_endpoint_auth_methods_supported": ["none", "client_secret_basic", "client_secret_post"]
    }))
}

fn problem(status: StatusCode, error: &str) -> Response {
    (status, Json(json!({"error": error}))).into_response()
}

fn valid_redirect(value: &str) -> bool {
    if value.len() > 2000 || value.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let Ok(url) = Url::parse(value) else {
        return false;
    };
    let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    url.fragment().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && (url.scheme() == "https" || (url.scheme() == "http" && local))
}

#[derive(Deserialize)]
struct Registration {
    redirect_uris: Vec<String>,
    client_name: Option<String>,
    token_endpoint_auth_method: Option<String>,
}

async fn register(State(app): State<App>, Json(data): Json<Registration>) -> Result<Response> {
    if !allow(&app.registration_rate, 3600, 200) {
        return Ok(problem(
            StatusCode::TOO_MANY_REQUESTS,
            "temporarily_unavailable",
        ));
    }
    if data.redirect_uris.is_empty()
        || data.redirect_uris.len() > 10
        || !data.redirect_uris.iter().all(|uri| valid_redirect(uri))
    {
        return Ok(problem(StatusCode::BAD_REQUEST, "invalid_redirect_uri"));
    }
    let method = data
        .token_endpoint_auth_method
        .as_deref()
        .unwrap_or("client_secret_basic");
    if !matches!(
        method,
        "none" | "client_secret_basic" | "client_secret_post"
    ) {
        return Ok(problem(StatusCode::BAD_REQUEST, "invalid_client_metadata"));
    }
    let name: String = data
        .client_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Web-Agent")
        .chars()
        .take(100)
        .collect();
    let id = token();
    let secret = (method != "none").then(token);
    let db = app.db.conn();
    db.execute("DELETE FROM oauth_codes WHERE expires <= ?1", [now()])?;
    db.execute("DELETE FROM oauth_tokens WHERE expires <= ?1", [now()])?;
    db.execute("DELETE FROM oauth_clients WHERE created < ?1 AND id NOT IN (SELECT client FROM oauth_tokens)
                AND id NOT IN (SELECT client FROM oauth_codes)", [now() - 86_400])?;
    db.execute("INSERT INTO oauth_clients (id, auth_method, secret_hash, name, redirects, created) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![id, method, secret.as_deref().map(hash), name, json!(data.redirect_uris).to_string(), now()])?;
    let mut result = json!({
        "client_id": id, "client_name": name, "redirect_uris": data.redirect_uris, "scope": SCOPE,
        "token_endpoint_auth_method": method, "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"], "client_id_issued_at": now()
    });
    if let Some(secret) = secret {
        result["client_secret"] = json!(secret);
        result["client_secret_expires_at"] = json!(0);
    }
    Ok((StatusCode::CREATED, Json(result)).into_response())
}

struct Client {
    name: String,
    method: String,
    secret: Option<String>,
    redirects: Vec<String>,
}

fn client(db: &Connection, id: &str) -> Result<Option<Client>> {
    let row = db
        .query_row(
            "SELECT name, auth_method, secret_hash, redirects FROM oauth_clients WHERE id = ?1",
            [id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, String>(3)?,
                ))
            },
        )
        .optional()?;
    row.map(|(name, method, secret, redirects)| {
        Ok(Client {
            name,
            method,
            secret,
            redirects: serde_json::from_str(&redirects).map_err(Error::internal)?,
        })
    })
    .transpose()
}

#[derive(Deserialize)]
struct Authorization {
    client_id: String,
    redirect_uri: String,
    response_type: String,
    code_challenge: String,
    code_challenge_method: String,
    state: Option<String>,
    scope: Option<String>,
    resource: Option<String>,
}

impl Authorization {
    fn callback(&self, key: &str, value: &str) -> Result<Redirect> {
        let mut url = Url::parse(&self.redirect_uri).map_err(Error::internal)?;
        {
            let mut query = url.query_pairs_mut();
            query.append_pair(key, value);
            if let Some(state) = &self.state {
                query.append_pair("state", state);
            }
        }
        Ok(Redirect::to(url.as_str()))
    }

    fn error(&self, app: &App) -> Option<&'static str> {
        if self.response_type != "code" {
            return Some("unsupported_response_type");
        }
        if self.code_challenge_method != "S256"
            || self.code_challenge.len() != 43
            || !pkce_chars(&self.code_challenge)
        {
            return Some("invalid_request");
        }
        if self
            .scope
            .as_ref()
            .is_some_and(|s| s.split_whitespace().any(|scope| scope != SCOPE))
        {
            return Some("invalid_scope");
        }
        if self
            .resource
            .as_deref()
            .is_some_and(|value| value != resource(app))
        {
            return Some("invalid_target");
        }
        None
    }

    fn checked_client(&self, app: &App) -> Result<Client> {
        let found = client(&app.db.conn(), &self.client_id)?;
        found
            .filter(|record| record.redirects.contains(&self.redirect_uri))
            .ok_or_else(|| Error::bad("Agent oder Rücksprungadresse sind ungültig."))
    }
}

fn pkce_chars(value: &str) -> bool {
    value
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b))
}

async fn authorize(
    State(app): State<App>,
    headers: HeaderMap,
    RawQuery(raw): RawQuery,
    Query(fields): Query<Authorization>,
) -> Result<Response> {
    let client = fields.checked_client(&app)?;
    if let Some(problem) = fields.error(&app) {
        return Ok(fields.callback("error", problem)?.into_response());
    }
    let raw = raw.unwrap_or_default();
    if auth::signed_in(&app, &headers)?.is_none() {
        return Ok(auth::redirect_to_login(&format!("/oauth/authorize?{raw}")));
    }
    let body = format!(
        r#"<main class="login"><h1>Web-Agent verbinden</h1>
    <p><strong>{}</strong> möchte deine Entwürfe lesen und bearbeiten.</p>
    <form method="post" action="/oauth/authorize?{}">
    <div class="actions"><button name="allow" value="yes">Zugriff erlauben</button>
    <button class="quiet" name="allow" value="no">Ablehnen</button></div></form></main>"#,
        escape(&client.name),
        escape(&raw)
    );
    let mut response = crate::workshop::page("Web-Agent verbinden", &body, "").into_response();
    // Chromium applies form-action to the redirect from the consent POST.
    let callback = Url::parse(&fields.redirect_uri).map_err(Error::internal)?;
    response.headers_mut().insert(
        header::CONTENT_SECURITY_POLICY,
        crate::workshop::page_csp(&app, Some(&callback)),
    );
    Ok(response)
}

#[derive(Deserialize)]
struct Consent {
    allow: String,
}

async fn consent(
    State(app): State<App>,
    Teacher(teacher): Teacher,
    headers: HeaderMap,
    Query(fields): Query<Authorization>,
    Form(choice): Form<Consent>,
) -> Result<Redirect> {
    auth::cookie_mutation(&app, &headers)?;
    fields.checked_client(&app)?;
    if let Some(problem) = fields.error(&app) {
        return fields.callback("error", problem);
    }
    if choice.allow != "yes" {
        return fields.callback("error", "access_denied");
    }
    let code = token();
    app.db.conn().execute(
        "INSERT INTO oauth_codes (hash, client, teacher, redirect, challenge, expires) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![hash(&code), fields.client_id, teacher, fields.redirect_uri, fields.code_challenge, now() + 600],
    )?;
    fields.callback("code", &code)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct TokenRequest {
    grant_type: String,
    client_id: String,
    client_secret: Option<String>,
    code: String,
    code_verifier: String,
    redirect_uri: String,
    refresh_token: String,
    resource: Option<String>,
}

fn identify(db: &Connection, headers: &HeaderMap, form: &TokenRequest) -> Result<Option<String>> {
    let authorization = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok());
    let (method, id, secret) = if let Some(value) = authorization {
        let Some((scheme, value)) = value.split_once(' ') else {
            return Ok(None);
        };
        if !scheme.eq_ignore_ascii_case("Basic") {
            return Ok(None);
        }
        let Some(decoded) = STANDARD
            .decode(value)
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
        else {
            return Ok(None);
        };
        let Some((id, secret)) = decoded.split_once(':') else {
            return Ok(None);
        };
        (
            "client_secret_basic",
            id.to_owned(),
            Some(secret.to_owned()),
        )
    } else {
        let method = if form.client_secret.is_some() {
            "client_secret_post"
        } else {
            "none"
        };
        (method, form.client_id.clone(), form.client_secret.clone())
    };
    let Some(record) = client(db, &id)? else {
        return Ok(None);
    };
    if method != record.method {
        return Ok(None);
    }
    match (record.secret, secret) {
        (None, None) => Ok(Some(id)),
        (Some(expected), Some(provided))
            if bool::from(expected.as_bytes().ct_eq(hash(&provided).as_bytes())) =>
        {
            Ok(Some(id))
        }
        _ => Ok(None),
    }
}

async fn exchange(
    State(app): State<App>,
    headers: HeaderMap,
    Form(form): Form<TokenRequest>,
) -> Result<Response> {
    if form
        .resource
        .as_deref()
        .is_some_and(|value| value != resource(&app))
    {
        return Ok(problem(StatusCode::BAD_REQUEST, "invalid_target"));
    }
    let mut db = app.db.conn();
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let Some(client) = identify(&tx, &headers, &form)? else {
        return Ok(problem(StatusCode::UNAUTHORIZED, "invalid_client"));
    };
    let now = now();
    let (teacher, consumed) = match form.grant_type.as_str() {
        "authorization_code" => {
            if !(43..=128).contains(&form.code_verifier.len()) || !pkce_chars(&form.code_verifier) {
                return Ok(problem(StatusCode::BAD_REQUEST, "invalid_grant"));
            }
            let code = hash(&form.code);
            let teacher = tx.query_row(
                "DELETE FROM oauth_codes WHERE hash = ?1 AND client = ?2 AND redirect = ?3 AND challenge = ?4 AND expires > ?5
                 RETURNING teacher", params![code, client, form.redirect_uri, hash(&form.code_verifier), now], |r| r.get::<_, String>(0),
            ).optional()?;
            (teacher, None)
        }
        "refresh_token" => {
            let refresh = hash(&form.refresh_token);
            let teacher = tx.query_row(
                "DELETE FROM oauth_tokens WHERE hash = ?1 AND client = ?2 AND kind = 'refresh' AND expires > ?3 RETURNING teacher",
                params![refresh, client, now], |r| r.get::<_, String>(0),
            ).optional()?;
            (teacher, Some(refresh))
        }
        _ => return Ok(problem(StatusCode::BAD_REQUEST, "unsupported_grant_type")),
    };
    let Some(teacher) = teacher else {
        return Ok(problem(StatusCode::BAD_REQUEST, "invalid_grant"));
    };
    if consumed.is_some() {
        tx.execute(
            "DELETE FROM oauth_tokens WHERE teacher = ?1 AND client = ?2 AND kind = 'access'",
            params![teacher, client],
        )?;
    } else {
        // Reconnecting replaces an existing grant for this client and account.
        tx.execute(
            "DELETE FROM oauth_tokens WHERE teacher = ?1 AND client = ?2",
            params![teacher, client],
        )?;
    }
    let (access, refresh) = (token(), token());
    tx.execute(
        "INSERT INTO oauth_tokens (hash, kind, client, teacher, expires) VALUES
        (?1, 'access', ?3, ?4, ?5), (?2, 'refresh', ?3, ?4, ?6)",
        params![
            hash(&access),
            hash(&refresh),
            client,
            teacher,
            now + ACCESS_LIFE,
            now + REFRESH_LIFE
        ],
    )?;
    tx.commit()?;
    Ok(Json(json!({
        "access_token": access, "refresh_token": refresh, "token_type": "Bearer",
        "expires_in": ACCESS_LIFE, "scope": SCOPE
    }))
    .into_response())
}

pub struct Bearer(pub String);

impl FromRequestParts<App> for Bearer {
    type Rejection = Response;
    async fn from_request_parts(
        parts: &mut Parts,
        app: &App,
    ) -> std::result::Result<Self, Response> {
        let credential = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split_once(' '))
            .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("Bearer"))
            .map(|(_, value)| value);
        if let Some(value) = credential {
            let owner = app.db.conn().query_row(
                "SELECT teacher FROM oauth_tokens WHERE hash = ?1 AND kind = 'access' AND expires > ?2",
                params![hash(value), now()], |r| r.get::<_, String>(0),
            ).optional().map_err(|e| Error::internal(e).into_response())?;
            if let Some(teacher) = owner {
                return Ok(Bearer(teacher));
            }
        }
        let invalid = if credential.is_some() {
            ", error=\"invalid_token\""
        } else {
            ""
        };
        let challenge = format!(
            "Bearer resource_metadata=\"{}/.well-known/oauth-protected-resource/mcp\", scope=\"{SCOPE}\"{invalid}",
            app.teacher
        );
        Err((
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, challenge)],
        )
            .into_response())
    }
}

async fn connections(State(app): State<App>, Teacher(teacher): Teacher) -> Result<Json<Value>> {
    let db = app.db.conn();
    let mut query = db.prepare(
        "SELECT c.id, c.name FROM oauth_clients c JOIN oauth_tokens t ON t.client = c.id
        WHERE t.kind = 'refresh' AND t.expires > ?1 AND t.teacher = ?2 ORDER BY c.name",
    )?;
    let entries = query
        .query_map(params![now(), teacher], |r| {
            Ok(json!({
                "id": r.get::<_, String>(0)?, "name": r.get::<_, String>(1)?
            }))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Json(json!(entries)))
}

async fn disconnect(
    State(app): State<App>,
    Teacher(teacher): Teacher,
    headers: HeaderMap,
    Path(client): Path<String>,
) -> Result<StatusCode> {
    auth::cookie_mutation(&app, &headers)?;
    let mut db = app.db.conn();
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute(
        "DELETE FROM oauth_tokens WHERE teacher = ?1 AND client = ?2",
        params![teacher, client],
    )?;
    tx.execute(
        "DELETE FROM oauth_codes WHERE teacher = ?1 AND client = ?2",
        params![teacher, client],
    )?;
    tx.commit()?;
    Ok(StatusCode::NO_CONTENT)
}

pub fn routes() -> Router<App> {
    Router::new()
        .route(
            "/.well-known/oauth-protected-resource",
            get(protected_resource),
        )
        .route(
            "/.well-known/oauth-protected-resource/mcp",
            get(protected_resource),
        )
        .route("/.well-known/oauth-authorization-server", get(metadata))
        .route("/oauth/register", post(register))
        .route("/oauth/authorize", get(authorize).post(consent))
        .route("/oauth/token", post(exchange))
        .route("/api/oauth/connections", get(connections))
        .route("/api/oauth/connections/{client}", delete(disconnect))
}
