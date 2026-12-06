mod auth;
mod brand;
mod browser;
mod catalog;
mod curriculum;
mod db;
mod lesson;
mod libs;
mod mcp;
mod oauth;
mod preview;
mod profile;
mod project;
mod workshop;

use std::{
    collections::HashMap,
    env,
    io::{BufRead, IsTerminal},
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

use axum::{
    Router,
    extract::{DefaultBodyLimit, Request, State},
    http::{HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use rand::{RngCore, rngs::OsRng};
use serde_json::json;
use sha2::{Digest, Sha256};
use url::Url;

/// One site: a workshop origin and its exercise origin over shared settings.
/// `dev tunnel` serves a public and a local site from one process, so both
/// see the same drafts and live changes.
#[derive(Clone)]
struct App {
    settings: Arc<Settings>,
    teacher: String,
    lesson: String,
}

impl std::ops::Deref for App {
    type Target = Settings;
    fn deref(&self) -> &Settings {
        &self.settings
    }
}

struct Settings {
    db: db::Db,
    /// Origins of MCP Apps hosts allowed to embed the chat preview, `*.` for any subdomain.
    chat_hosts: Vec<String>,
    preview_key: [u8; 32],
    /// Sign-in attempts per client address.
    login_rate: Keyed,
    /// Failed sign-ins per account.
    login_failures: Keyed,
    password_slots: tokio::sync::Semaphore,
    registration_rate: Mutex<(i64, u32)>,
    signup_rate: Mutex<(i64, u32)>,
    browser: Option<browser::Browser>,
}

#[derive(Debug)]
struct Error(StatusCode, String);

type Result<T> = std::result::Result<T, Error>;

impl Error {
    fn bad(message: impl Into<String>) -> Self {
        Self(StatusCode::BAD_REQUEST, message.into())
    }
    fn missing() -> Self {
        Self(StatusCode::NOT_FOUND, "Entwurf nicht gefunden.".into())
    }
    fn conflict(message: impl Into<String>) -> Self {
        Self(StatusCode::CONFLICT, message.into())
    }
    fn unauthorized() -> Self {
        Self(StatusCode::UNAUTHORIZED, "Bitte melde dich an.".into())
    }
    fn internal(error: impl std::fmt::Display) -> Self {
        eprintln!("{error}");
        Self(StatusCode::INTERNAL_SERVER_ERROR, "Interner Fehler.".into())
    }
}
impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Self {
        Self::internal(error)
    }
}
impl IntoResponse for Error {
    fn into_response(self) -> Response {
        (self.0, axum::Json(json!({"error": self.1}))).into_response()
    }
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}
fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    OsRng.fill_bytes(&mut bytes);
    bytes
}
fn token() -> String {
    URL_SAFE_NO_PAD.encode(random::<32>())
}
fn hash(value: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(value.as_bytes()))
}

/// Fixed-window counters per key, such as a client address or an account.
#[derive(Default)]
struct Keyed(Mutex<HashMap<String, (i64, u32)>>);

impl Keyed {
    /// Whether `key` already reached `limit` events in its current window.
    fn blocked(&self, key: &str, seconds: i64, limit: u32) -> bool {
        let map = self.0.lock().unwrap();
        map.get(key)
            .is_some_and(|&(start, count)| now() - start < seconds && count >= limit)
    }

    fn record(&self, key: &str, seconds: i64) {
        let now = now();
        let mut map = self.0.lock().unwrap();
        if map.len() >= 10_000 {
            map.retain(|_, entry| now - entry.0 < seconds);
            if map.len() >= 100_000 {
                map.clear();
            }
        }
        let entry = map.entry(key.to_owned()).or_insert((now, 0));
        if now - entry.0 >= seconds {
            *entry = (now, 0);
        }
        entry.1 = entry.1.saturating_add(1);
    }

    /// Counts one event for `key` unless that would exceed `limit` per window.
    fn allow(&self, key: &str, seconds: i64, limit: u32) -> bool {
        if self.blocked(key, seconds, limit) {
            return false;
        }
        self.record(key, seconds);
        true
    }
}

fn allow(rate: &Mutex<(i64, u32)>, seconds: i64, limit: u32) -> bool {
    let mut rate = rate.lock().unwrap();
    if now() - rate.0 >= seconds {
        *rate = (now(), 0);
    }
    if rate.1 >= limit {
        return false;
    }
    rate.1 += 1;
    true
}

fn env_or(name: &str, default: &str) -> String {
    env::var(name).unwrap_or_else(|_| default.into())
}

fn origin(setting: &str, default: &str) -> std::result::Result<Url, Box<dyn std::error::Error>> {
    let url = Url::parse(&env_or(setting, default))?;
    let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    if !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
        || !(url.scheme() == "https" || (url.scheme() == "http" && local))
    {
        return Err(format!("{setting} muss ein HTTPS-Origin sein (lokal auch HTTP).").into());
    }
    Ok(url)
}

const CHAT_HOSTS: &str = "https://claude.ai https://*.claudemcpcontent.com https://chatgpt.com https://*.oaiusercontent.com";

fn chat_hosts() -> std::result::Result<Vec<String>, Box<dyn std::error::Error>> {
    let hosts: Vec<String> = env_or("THIA_CHAT_HOSTS", CHAT_HOSTS)
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    for host in &hosts {
        let name = host.strip_prefix("https://").unwrap_or_default();
        let name = name.strip_prefix("*.").unwrap_or(name);
        let valid = name.contains('.')
            && name.split('.').all(|label| {
                !label.is_empty() && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            });
        if !valid {
            return Err(format!(
                "THIA_CHAT_HOSTS: „{host}“ ist kein https://host oder https://*.host."
            )
            .into());
        }
    }
    Ok(hosts)
}

async fn headers(request: Request, next: Next) -> Response {
    let path = request.uri().path();
    let catalog_page = path == "/catalog"
        || path
            .strip_prefix("/catalog/")
            .is_some_and(|id| !id.contains('/'));
    let mut response = next.run(request).await;
    let indexable = catalog_page && response.status() == StatusCode::OK;
    let h = response.headers_mut();
    // Versioned library files set their own long-lived Cache-Control.
    h.entry(header::CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("no-store"));
    h.entry(header::REFERRER_POLICY)
        .or_insert(HeaderValue::from_static("no-referrer"));
    if !indexable {
        h.insert(
            "x-robots-tag",
            HeaderValue::from_static("noindex, nofollow"),
        );
    }
    h.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    h.insert("x-dns-prefetch-control", HeaderValue::from_static("off"));
    h.insert(
        "permissions-policy",
        HeaderValue::from_static("camera=(), microphone=(), geolocation=(), payment=(), usb=(), serial=(), hid=(), display-capture=(), screen-wake-lock=(), publickey-credentials-get=()"),
    );
    response
}

async fn teacher_origin(State(app): State<App>, request: Request, next: Next) -> Response {
    if request
        .headers()
        .get(header::ORIGIN)
        .is_some_and(|origin| origin != app.teacher.as_str())
        && !request.uri().path().starts_with("/.well-known/")
        && request.uri().path() != "/oauth/token"
        && request.uri().path() != "/oauth/register"
    {
        // Typically a workshop tab on another address than THIA_TEACHER_ORIGIN.
        return Error(
            StatusCode::FORBIDDEN,
            format!(
                "Der Workshop ist unter {} eingerichtet. Öffne ihn dort und versuche es erneut.",
                app.teacher
            ),
        )
        .into_response();
    }
    next.run(request).await
}

#[tokio::main]
async fn main() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let db = db::Db::open(&env_or("THIA_DATABASE", "data/interaktiv.sqlite3"))?;
    let args: Vec<_> = env::args().skip(1).collect();
    match args.as_slice() {
        [command, email] if command == "teacher" => {
            let stdin = std::io::stdin();
            let password = if stdin.is_terminal() {
                rpassword::prompt_password("Passwort: ")?
            } else {
                stdin.lock().lines().next().transpose()?.unwrap_or_default()
            };
            auth::create_teacher(&db, email, &password)?;
            println!("Lehrkraftkonto angelegt.");
            return Ok(());
        }
        [command] if command == "invite" => {
            let teacher = origin("THIA_TEACHER_ORIGIN", "http://localhost:3000")?;
            let invite = auth::create_invite(&db)?;
            println!(
                "{}/signup?invite={invite}",
                teacher.origin().ascii_serialization()
            );
            println!("Einmal verwendbar, 14 Tage gültig.");
            return Ok(());
        }
        [command, email] if command == "seed-demos" => {
            for line in catalog::seed_demos(&mut db.conn(), email)? {
                println!("{line}");
            }
            return Ok(());
        }
        [] => {}
        _ => {
            return Err(
                "Aufruf: schule-theadoc [teacher E-MAIL | invite | seed-demos E-MAIL]".into(),
            );
        }
    }

    let teacher = origin("THIA_TEACHER_ORIGIN", "http://localhost:3000")?;
    let lesson = origin("THIA_LESSON_ORIGIN", "http://127.0.0.1:3001")?;
    if teacher.host_str() == lesson.host_str() {
        return Err("Workshop und Übungen brauchen unterschiedliche Hostnamen.".into());
    }
    let chat_hosts = chat_hosts()?;
    let settings = Arc::new(Settings {
        db,
        chat_hosts,
        preview_key: random(),
        login_rate: Keyed::default(),
        login_failures: Keyed::default(),
        password_slots: tokio::sync::Semaphore::new(2),
        registration_rate: Mutex::default(),
        signup_rate: Mutex::default(),
        browser: browser::Browser::from_env(),
    });
    match &settings.browser {
        Some(browser) => println!("Browser-Vorschau mit {}", browser.program().display()),
        None => println!("Browser-Vorschau aus: THIA_PREVIEW_BROWSER ist nicht gesetzt."),
    }
    let mut servers = tokio::task::JoinSet::new();
    let site = |teacher: &Url, lesson: &Url| App {
        settings: settings.clone(),
        teacher: teacher.origin().ascii_serialization().into(),
        lesson: lesson.origin().ascii_serialization().into(),
    };
    serve(
        &mut servers,
        site(&teacher, &lesson),
        &env_or("THIA_TEACHER_BIND", "127.0.0.1:3000"),
        &env_or("THIA_LESSON_BIND", "127.0.0.1:3001"),
    )
    .await?;
    // A second, local site next to public origins, for development only.
    if let (Ok(teacher_bind), Ok(lesson_bind)) = (
        env::var("THIA_LOCAL_TEACHER_BIND"),
        env::var("THIA_LOCAL_LESSON_BIND"),
    ) {
        let port = |bind: &str| {
            bind.rsplit_once(':')
                .map_or("", |(_, port)| port)
                .to_owned()
        };
        let teacher = Url::parse(&format!("http://localhost:{}", port(&teacher_bind)))?;
        let lesson = Url::parse(&format!("http://127.0.0.1:{}", port(&lesson_bind)))?;
        serve(
            &mut servers,
            site(&teacher, &lesson),
            &teacher_bind,
            &lesson_bind,
        )
        .await?;
    }
    while let Some(result) = servers.join_next().await {
        result??;
    }
    Ok(())
}

async fn serve(
    servers: &mut tokio::task::JoinSet<std::io::Result<()>>,
    app: App,
    teacher_bind: &str,
    lesson_bind: &str,
) -> std::result::Result<(), Box<dyn std::error::Error>> {
    let (teacher_router, lesson_router) = routers(&app);
    let teacher_socket = tokio::net::TcpListener::bind(teacher_bind).await?;
    let lesson_socket = tokio::net::TcpListener::bind(lesson_bind).await?;
    println!(
        "Workshop {0}/workshop · Übungskatalog {0}/catalog · MCP {0}/mcp",
        app.teacher
    );
    servers.spawn(async move {
        axum::serve(
            teacher_socket,
            teacher_router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
    });
    servers.spawn(async move { axum::serve(lesson_socket, lesson_router).await });
    Ok(())
}

fn routers(app: &App) -> (Router, Router) {
    let teacher_router = workshop::with_csp(
        Router::new()
            .merge(workshop::routes())
            .merge(catalog::routes())
            .merge(profile::routes())
            .merge(auth::routes())
            .merge(oauth::routes())
            .merge(mcp::routes())
            .merge(brand::routes()),
        app,
    )
    .layer(middleware::from_fn_with_state(app.clone(), teacher_origin))
    .layer(DefaultBodyLimit::max(768 * 1024))
    .layer(middleware::from_fn(headers))
    .with_state(app.clone());
    let lesson_router = lesson::routes()
        .merge(brand::routes())
        .layer(middleware::from_fn(headers))
        .with_state(app.clone());
    (teacher_router, lesson_router)
}

#[cfg(test)]
mod tests;
