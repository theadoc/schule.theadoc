use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier, password_hash::SaltString};
use std::{
    convert::Infallible,
    net::{IpAddr, SocketAddr},
};

use axum::{
    Form, Router,
    extract::{ConnectInfo, FromRequestParts, State},
    http::{HeaderMap, StatusCode, header, request::Parts},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;

use crate::{App, Error, Result, allow, db::Db, hash, now, random, token};

const SESSION_LIFE: i64 = 7 * 86_400;
/// Sign-up links from `schule-theadoc invite` stay valid this long.
const INVITE_LIFE: i64 = 14 * 86_400;
/// Over HTTPS the `__Host-` prefix keeps sibling subdomains from setting the cookie.
const SECURE_COOKIE: &str = "__Host-thia_session";
const COOKIE: &str = "thia_session";
/// Sign-in attempts per client address and minute. Generous, because a school
/// shares one IPv4 address.
const LOGIN_PER_CLIENT: u32 = 30;
/// Failed sign-ins per account within `LOGIN_FAILURE_WINDOW` before it rejects attempts.
const LOGIN_FAILURES: u32 = 10;
const LOGIN_FAILURE_WINDOW: i64 = 15 * 60;
const DUMMY_HASH: &str = "$argon2id$v=19$m=19456,t=2,p=1$JL1ZNQrPcDpjM0K4p+5VUA$IqI36VX8KpbJB8Wg2nKEg0jUW3omLnnSM0yUDaJO4qQ";

pub struct Teacher(pub String);

fn normalize_email(email: &str) -> String {
    email.trim().to_lowercase()
}

fn check_account(email: &str, password: &str) -> std::result::Result<(), &'static str> {
    if email.len() > 254
        || !email.contains('@')
        || email.chars().any(char::is_whitespace)
        || password.chars().count() < 12
        || password.len() > 1024
    {
        return Err(
            "E-Mail-Adresse und Passwort (mindestens 12 Zeichen, höchstens 1024 Byte) prüfen.",
        );
    }
    Ok(())
}

fn hash_password(password: &str) -> std::result::Result<String, String> {
    let salt = SaltString::encode_b64(&random::<16>()).map_err(|e| e.to_string())?;
    Ok(Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map_err(|e| e.to_string())?
        .to_string())
}

/// Inserts a teacher and returns its id, or `None` when the email is taken.
fn insert_teacher(db: &Db, email: &str, password: &str) -> rusqlite::Result<Option<String>> {
    let id = token();
    let inserted = db.conn().execute(
        "INSERT INTO teachers (id, email, password) VALUES (?1, ?2, ?3) ON CONFLICT(email) DO NOTHING",
        params![id, email, password],
    )?;
    Ok((inserted == 1).then_some(id))
}

/// Creates a one-time sign-up token. Only its hash is stored.
pub fn create_invite(db: &Db) -> rusqlite::Result<String> {
    let value = token();
    db.conn().execute(
        "INSERT INTO invites (hash, expires) VALUES (?1, ?2)",
        params![hash(&value), now() + INVITE_LIFE],
    )?;
    Ok(value)
}

fn invite_open(db: &Db, invite: &str) -> rusqlite::Result<bool> {
    db.conn().query_row(
        "SELECT EXISTS(SELECT 1 FROM invites WHERE hash = ?1 AND used_by IS NULL AND expires > ?2)",
        params![hash(invite), now()],
        |r| r.get(0),
    )
}

enum Signup {
    Created(String),
    Taken,
    Uninvited,
}

/// Inserts a teacher and uses up the invite in one transaction.
fn insert_invited_teacher(
    db: &Db,
    email: &str,
    password: &str,
    invite: &str,
) -> rusqlite::Result<Signup> {
    let mut conn = db.conn();
    let tx = conn.transaction()?;
    let id = token();
    let inserted = tx.execute(
        "INSERT INTO teachers (id, email, password) VALUES (?1, ?2, ?3) ON CONFLICT(email) DO NOTHING",
        params![id, email, password],
    )?;
    if inserted == 0 {
        return Ok(Signup::Taken);
    }
    let used = tx.execute(
        "UPDATE invites SET used_by = ?1 WHERE hash = ?2 AND used_by IS NULL AND expires > ?3",
        params![id, hash(invite), now()],
    )?;
    if used == 0 {
        return Ok(Signup::Uninvited);
    }
    tx.commit()?;
    Ok(Signup::Created(id))
}

pub fn create_teacher(
    db: &Db,
    email: &str,
    password: &str,
) -> std::result::Result<(), Box<dyn std::error::Error>> {
    let email = normalize_email(email);
    check_account(&email, password)?;
    let password = hash_password(password)?;
    insert_teacher(db, &email, &password)?
        .ok_or("Für diese E-Mail-Adresse gibt es schon ein Konto.")?;
    Ok(())
}

fn cookie_name(app: &App) -> &'static str {
    if app.teacher.starts_with("https:") {
        SECURE_COOKIE
    } else {
        COOKIE
    }
}

fn session<'a>(app: &App, headers: &'a HeaderMap) -> Option<&'a str> {
    let name = cookie_name(app);
    headers
        .get(header::COOKIE)?
        .to_str()
        .ok()?
        .split(';')
        .filter_map(|pair| pair.trim().split_once('='))
        .find_map(|(key, value)| (key == name).then_some(value))
}

pub fn signed_in(app: &App, headers: &HeaderMap) -> Result<Option<Teacher>> {
    let Some(session) = session(app, headers) else {
        return Ok(None);
    };
    Ok(app
        .db
        .conn()
        .query_row(
            "SELECT teacher FROM sessions WHERE hash = ?1 AND expires > ?2",
            params![hash(session), now()],
            |r| r.get(0).map(Teacher),
        )
        .optional()?)
}

impl FromRequestParts<App> for Teacher {
    type Rejection = Error;
    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self> {
        signed_in(app, &parts.headers)?.ok_or_else(Error::unauthorized)
    }
}

/// The client's address for rate limits. Behind the local reverse proxy it is
/// the proxy's last `X-Forwarded-For` entry. IPv6 clients count per /64 network.
pub struct Client(String);

impl<S: Sync> FromRequestParts<S> for Client {
    type Rejection = Infallible;
    async fn from_request_parts(parts: &mut Parts, _: &S) -> std::result::Result<Self, Infallible> {
        let peer = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|info| info.0.ip());
        let forwarded = || -> Option<IpAddr> {
            let header = parts.headers.get("x-forwarded-for")?.to_str().ok()?;
            header.rsplit(',').next()?.trim().parse().ok()
        };
        let ip = match peer {
            Some(ip) if !ip.is_loopback() => Some(ip),
            _ => forwarded().or(peer),
        };
        Ok(Client(match ip {
            Some(IpAddr::V6(ip)) if ip.to_ipv4_mapped().is_none() => {
                let s = ip.segments();
                format!("{:x}:{:x}:{:x}:{:x}::/64", s[0], s[1], s[2], s[3])
            }
            Some(IpAddr::V6(ip)) => ip.to_ipv4_mapped().unwrap().to_string(),
            Some(ip) => ip.to_string(),
            None => "unknown".into(),
        }))
    }
}

pub fn cookie_mutation(app: &App, headers: &HeaderMap) -> Result<()> {
    if headers
        .get(header::ORIGIN)
        .is_some_and(|value| value == app.teacher.as_str())
    {
        return Ok(());
    }
    Err(Error(
        StatusCode::FORBIDDEN,
        "Anfrage vom Workshop erwartet.".into(),
    ))
}

fn session_cookie(app: &App, value: &str, seconds: i64) -> String {
    let secure = if app.teacher.starts_with("https:") {
        "; Secure"
    } else {
        ""
    };
    let name = cookie_name(app);
    format!("{name}={value}; Path=/; HttpOnly; SameSite=Lax; Max-Age={seconds}{secure}")
}

fn login_page(message: &str, next: &str, status: StatusCode) -> Response {
    let body = format!(
        r#"<main class="login"><h1>{stacked}</h1>
    <p>Workshop für Lehrkräfte</p>{message}
    <form action="/login" method="post">
    <input type="hidden" name="next" value="{}">
    <label>E-Mail <input name="email" type="email" autocomplete="username" required></label>
    <label>Passwort <input name="password" type="password" autocomplete="current-password" required></label>
    <button>Anmelden</button></form>
    <p>Konten für Lehrkräfte gibt es auf Einladung.</p></main>"#,
        crate::project::escape(next),
        stacked = crate::brand::STACKED.trim(),
    );
    (status, crate::workshop::page("Anmelden", &body, "")).into_response()
}

fn signup_page(
    message: &str,
    next: &str,
    email: &str,
    invite: &str,
    status: StatusCode,
) -> Response {
    let body = format!(
        r#"<main class="login"><h1>{stacked}</h1>
    <p>Konto für Lehrkräfte anlegen</p>{message}
    <form action="/signup" method="post">
    <input type="hidden" name="next" value="{}">
    <input type="hidden" name="invite" value="{}">
    <label>E-Mail <input name="email" type="email" autocomplete="username" maxlength="254" value="{}" required></label>
    <label>Passwort (mindestens 12 Zeichen) <input name="password" type="password" autocomplete="new-password" minlength="12" required></label>
    <button>Registrieren</button></form>
    <p>Schon registriert? <a href="/login{}">Anmelden</a></p></main>"#,
        crate::project::escape(next),
        crate::project::escape(invite),
        crate::project::escape(email),
        crate::project::escape(&next_query(next)),
        stacked = crate::brand::STACKED.trim(),
    );
    (status, crate::workshop::page("Registrieren", &body, "")).into_response()
}

fn uninvited_page() -> Response {
    let body = format!(
        r#"<main class="login"><h1>{}</h1>
    <p role="alert">Konten gibt es nur auf Einladung. Diese Einladung fehlt, ist abgelaufen oder wurde schon verwendet.</p>
    <p><a href="/login">Zur Anmeldung</a></p></main>"#,
        crate::brand::STACKED.trim()
    );
    (
        StatusCode::FORBIDDEN,
        crate::workshop::page("Registrieren", &body, ""),
    )
        .into_response()
}

fn next_query(next: &str) -> String {
    if next == "/workshop" {
        return String::new();
    }
    "?".to_owned()
        + &url::form_urlencoded::Serializer::new(String::new())
            .append_pair("next", next)
            .finish()
}

fn login_next(next: &str) -> &str {
    let catalog = next.strip_prefix("/catalog/").is_some_and(|id| {
        !id.is_empty()
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    });
    if catalog || (next.starts_with("/oauth/authorize?") && !next.chars().any(char::is_control)) {
        next
    } else {
        "/workshop"
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Next {
    next: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Invited {
    next: String,
    invite: String,
}

async fn login_form(
    State(app): State<App>,
    headers: HeaderMap,
    axum::extract::Query(query): axum::extract::Query<Next>,
) -> Result<Response> {
    let next = login_next(&query.next);
    if signed_in(&app, &headers)?.is_some() {
        return Ok(Redirect::to(next).into_response());
    }
    Ok(login_page("", next, StatusCode::OK))
}

#[derive(Deserialize)]
struct Login {
    email: String,
    password: String,
    next: String,
}

async fn login(
    State(app): State<App>,
    Client(client): Client,
    headers: HeaderMap,
    Form(form): Form<Login>,
) -> Result<Response> {
    cookie_mutation(&app, &headers)?;
    let next = login_next(&form.next);
    let Ok(slot) = app.password_slots.try_acquire() else {
        return Ok(login_page(
            "<p role='alert'>Bitte versuche es gleich erneut.</p>",
            next,
            StatusCode::TOO_MANY_REQUESTS,
        ));
    };
    let email = normalize_email(&form.email);
    if !app.login_rate.allow(&client, 60, LOGIN_PER_CLIENT)
        || app
            .login_failures
            .blocked(&email, LOGIN_FAILURE_WINDOW, LOGIN_FAILURES)
    {
        return Ok(login_page(
            "<p role='alert'>Zu viele Anmeldeversuche. Bitte warte einige Minuten.</p>",
            next,
            StatusCode::TOO_MANY_REQUESTS,
        ));
    }
    let account: Option<(String, String)> = app
        .db
        .conn()
        .query_row(
            "SELECT id, password FROM teachers WHERE email = ?1",
            [&email],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let verified = tokio::task::spawn_blocking(move || {
        if form.password.len() > 1024 {
            return None;
        }
        let password = account.as_ref().map_or(DUMMY_HASH, |row| &row.1);
        let password = PasswordHash::new(password).ok()?;
        Argon2::default()
            .verify_password(form.password.as_bytes(), &password)
            .ok()?;
        account.map(|row| row.0)
    })
    .await
    .map_err(Error::internal)?;
    drop(slot);
    let Some(id) = verified else {
        app.login_failures.record(&email, LOGIN_FAILURE_WINDOW);
        return Ok(login_page(
            "<p role='alert'>E-Mail oder Passwort stimmt nicht.</p>",
            next,
            StatusCode::UNAUTHORIZED,
        ));
    };
    start_session(&app, &headers, &id, next)
}

fn start_session(app: &App, headers: &HeaderMap, teacher: &str, next: &str) -> Result<Response> {
    let value = token();
    let db = app.db.conn();
    db.execute("DELETE FROM sessions WHERE expires <= ?1", [now()])?;
    if let Some(old) = session(app, headers) {
        db.execute("DELETE FROM sessions WHERE hash = ?1", [hash(old)])?;
    }
    db.execute(
        "INSERT INTO sessions (hash, teacher, expires) VALUES (?1, ?2, ?3)",
        params![hash(&value), teacher, now() + SESSION_LIFE],
    )?;
    Ok((
        [(
            header::SET_COOKIE,
            session_cookie(app, &value, SESSION_LIFE),
        )],
        Redirect::to(next),
    )
        .into_response())
}

async fn signup_form(
    State(app): State<App>,
    headers: HeaderMap,
    axum::extract::Query(query): axum::extract::Query<Invited>,
) -> Result<Response> {
    let next = login_next(&query.next);
    if signed_in(&app, &headers)?.is_some() {
        return Ok(Redirect::to(next).into_response());
    }
    if !invite_open(&app.db, &query.invite)? {
        return Ok(uninvited_page());
    }
    Ok(signup_page("", next, "", &query.invite, StatusCode::OK))
}

#[derive(Deserialize)]
struct SignupForm {
    email: String,
    password: String,
    next: String,
    #[serde(default)]
    invite: String,
}

async fn signup(
    State(app): State<App>,
    headers: HeaderMap,
    Form(form): Form<SignupForm>,
) -> Result<Response> {
    cookie_mutation(&app, &headers)?;
    let next = login_next(&form.next);
    let email = normalize_email(&form.email);
    if !invite_open(&app.db, &form.invite)? {
        return Ok(uninvited_page());
    }
    let invite = form.invite;
    let retry = |message: &str, status| {
        signup_page(
            &format!("<p role='alert'>{message}</p>"),
            next,
            &email,
            &invite,
            status,
        )
    };
    if let Err(message) = check_account(&email, &form.password) {
        return Ok(retry(message, StatusCode::BAD_REQUEST));
    }
    let Ok(slot) = app.password_slots.try_acquire() else {
        return Ok(retry(
            "Bitte versuche es gleich erneut.",
            StatusCode::TOO_MANY_REQUESTS,
        ));
    };
    if !allow(&app.signup_rate, 3600, 100) {
        return Ok(retry(
            "Zu viele Registrierungen. Bitte versuche es später erneut.",
            StatusCode::TOO_MANY_REQUESTS,
        ));
    }
    let password = form.password;
    let password = tokio::task::spawn_blocking(move || hash_password(&password))
        .await
        .map_err(Error::internal)?
        .map_err(Error::internal)?;
    drop(slot);
    match insert_invited_teacher(&app.db, &email, &password, &invite)? {
        Signup::Created(id) => start_session(&app, &headers, &id, next),
        Signup::Taken => Ok(retry(
            "Für diese E-Mail-Adresse gibt es schon ein Konto. Bitte melde dich an.",
            StatusCode::CONFLICT,
        )),
        Signup::Uninvited => Ok(uninvited_page()),
    }
}

async fn logout(State(app): State<App>, headers: HeaderMap) -> Result<impl IntoResponse> {
    cookie_mutation(&app, &headers)?;
    if let Some(value) = session(&app, &headers) {
        app.db
            .conn()
            .execute("DELETE FROM sessions WHERE hash = ?1", [hash(value)])?;
    }
    Ok((
        [(header::SET_COOKIE, session_cookie(&app, "", 0))],
        Redirect::to("/login"),
    ))
}

pub fn routes() -> Router<App> {
    Router::new()
        .route("/login", get(login_form).post(login))
        .route("/signup", get(signup_form).post(signup))
        .route("/logout", post(logout))
}

pub fn redirect_to_login(next: &str) -> Response {
    let query = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("next", next)
        .finish();
    Redirect::to(&format!("/login?{query}")).into_response()
}
