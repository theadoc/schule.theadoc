use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier, password_hash::SaltString};
use axum::{
    Form, Router,
    extract::{FromRequestParts, State},
    http::{HeaderMap, StatusCode, header, request::Parts},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;

use crate::{App, Error, Result, allow, db::Db, hash, now, random, token};

const SESSION_LIFE: i64 = 7 * 86_400;
const COOKIE: &str = "thia_session";
const DUMMY_HASH: &str = "$argon2id$v=19$m=19456,t=2,p=1$JL1ZNQrPcDpjM0K4p+5VUA$IqI36VX8KpbJB8Wg2nKEg0jUW3omLnnSM0yUDaJO4qQ";

pub struct Teacher(pub String);

fn normalize_email(email: &str) -> String {
    email.trim().to_lowercase()
}

pub fn create_teacher(
    db: &Db,
    email: &str,
    password: &str,
) -> std::result::Result<(), Box<dyn std::error::Error>> {
    let email = normalize_email(email);
    if email.len() > 254
        || !email.contains('@')
        || email.chars().any(char::is_whitespace)
        || password.chars().count() < 12
        || password.len() > 1024
    {
        return Err(
            "E-Mail-Adresse und Passwort (mindestens 12 Zeichen, höchstens 1024 Byte) prüfen."
                .into(),
        );
    }
    let salt = SaltString::encode_b64(&random::<16>()).map_err(|e| e.to_string())?;
    let password = Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map_err(|e| e.to_string())?;
    db.conn().execute(
        "INSERT INTO teachers (id, email, password) VALUES (?1, ?2, ?3)",
        params![token(), email, password.to_string()],
    )?;
    Ok(())
}

fn session(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::COOKIE)?
        .to_str()
        .ok()?
        .split(';')
        .filter_map(|pair| pair.trim().split_once('='))
        .find_map(|(name, value)| (name == COOKIE).then_some(value))
}

pub fn signed_in(app: &App, headers: &HeaderMap) -> Result<Option<Teacher>> {
    let Some(session) = session(headers) else {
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
    format!("{COOKIE}={value}; Path=/; HttpOnly; SameSite=Lax; Max-Age={seconds}{secure}")
}

fn login_page(message: &str, next: &str, status: StatusCode) -> Response {
    let body = format!(
        r#"<main class="login"><h1>Thia Interaktiv</h1>
    <p>Workshop für Lehrkräfte</p>{message}
    <form action="/login" method="post">
    <input type="hidden" name="next" value="{}">
    <label>E-Mail <input name="email" type="email" autocomplete="username" required></label>
    <label>Passwort <input name="password" type="password" autocomplete="current-password" required></label>
    <button>Anmelden</button></form></main>"#,
        crate::project::escape(next)
    );
    (status, crate::workshop::page("Anmelden", &body, "")).into_response()
}

fn login_next(next: &str) -> &str {
    if next.starts_with("/oauth/authorize?") && !next.chars().any(char::is_control) {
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
    if !allow(&app.login_rate, 60, 60) {
        return Ok(login_page(
            "<p role='alert'>Zu viele Anmeldeversuche. Bitte warte kurz.</p>",
            next,
            StatusCode::TOO_MANY_REQUESTS,
        ));
    }
    let email = normalize_email(&form.email);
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
        return Ok(login_page(
            "<p role='alert'>E-Mail oder Passwort stimmt nicht.</p>",
            next,
            StatusCode::UNAUTHORIZED,
        ));
    };
    let value = token();
    let db = app.db.conn();
    db.execute("DELETE FROM sessions WHERE expires <= ?1", [now()])?;
    if let Some(old) = session(&headers) {
        db.execute("DELETE FROM sessions WHERE hash = ?1", [hash(old)])?;
    }
    db.execute(
        "INSERT INTO sessions (hash, teacher, expires) VALUES (?1, ?2, ?3)",
        params![hash(&value), id, now() + SESSION_LIFE],
    )?;
    Ok((
        [(
            header::SET_COOKIE,
            session_cookie(&app, &value, SESSION_LIFE),
        )],
        Redirect::to(next),
    )
        .into_response())
}

async fn logout(State(app): State<App>, headers: HeaderMap) -> Result<impl IntoResponse> {
    cookie_mutation(&app, &headers)?;
    if let Some(value) = session(&headers) {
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
        .route("/logout", post(logout))
}

pub fn redirect_to_login(next: &str) -> Response {
    let query = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("next", next)
        .finish();
    Redirect::to(&format!("/login?{query}")).into_response()
}
