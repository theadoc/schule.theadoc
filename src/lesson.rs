use axum::{
    Router,
    extract::{Path, Query, State},
    http::{HeaderValue, StatusCode, header},
    response::{Html, IntoResponse, Response},
    routing::get,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use hmac::{Hmac, Mac};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::json;
use sha2::Sha256;

use crate::{
    App, Error, Result, now,
    project::{self, Package},
    token,
};

const FRAME_JS: &str = include_str!("../web/frame.js");
const PLAYER_JS: &str = include_str!("../web/player.js");

fn preview_mac(app: &App, id: &str, version: i64, expires: i64) -> Hmac<Sha256> {
    let mut mac = Hmac::new_from_slice(&app.preview_key).expect("HMAC key");
    mac.update(format!("{id}:{version}:{expires}").as_bytes());
    mac
}

pub fn preview_url(app: &App, id: &str, version: i64) -> String {
    preview_grant(app, id, version).0
}

/// A signed preview URL for one draft version and its expiry as Unix seconds.
pub fn preview_grant(app: &App, id: &str, version: i64) -> (String, i64) {
    let expires = now() + 300;
    let key = URL_SAFE_NO_PAD.encode(
        preview_mac(app, id, version, expires)
            .finalize()
            .into_bytes(),
    );
    (
        format!(
            "{}/preview/{id}?version={version}&expires={expires}&key={key}",
            app.lesson
        ),
        expires,
    )
}

/// Whether `origin` is exactly an origin matched by one of the chat host patterns.
pub fn chat_origin(patterns: &[String], origin: &str) -> bool {
    let Some(name) = origin.strip_prefix("https://") else {
        return false;
    };
    let valid = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '.');
    valid
        && patterns.iter().any(|pattern| {
            let host = pattern.strip_prefix("https://").unwrap_or_default();
            match host.strip_prefix("*.") {
                Some(parent) => name
                    .strip_suffix(parent)
                    .is_some_and(|sub| sub.len() > 1 && sub.ends_with('.')),
                None => name == host,
            }
        })
}

#[derive(Deserialize)]
struct Preview {
    version: i64,
    expires: i64,
    key: String,
    /// Origin of the MCP Apps view that embeds the chat preview.
    host: Option<String>,
}

async fn preview(
    State(app): State<App>,
    Path(id): Path<String>,
    Query(grant): Query<Preview>,
) -> Result<Response> {
    let key = URL_SAFE_NO_PAD
        .decode(&grant.key)
        .map_err(|_| Error::missing())?;
    if now() >= grant.expires
        || preview_mac(&app, &id, grant.version, grant.expires)
            .verify_slice(&key)
            .is_err()
    {
        return Err(Error::missing());
    }
    if grant
        .host
        .as_ref()
        .is_some_and(|host| !chat_origin(&app.chat_hosts, host))
    {
        return Err(Error::missing());
    }
    let draft = app
        .db
        .conn()
        .query_row(
            "SELECT title, files FROM drafts WHERE id = ?1 AND version = ?2",
            params![id, grant.version],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?
        .ok_or_else(Error::missing)?;
    let files = serde_json::from_str(&draft.1).map_err(Error::internal)?;
    let package = project::bundle(&files).map_err(Error::bad)?;
    Ok(match grant.host {
        None => frame(
            Embed::by(&app.teacher),
            &app.lesson,
            &draft.0,
            &package,
            true,
        ),
        // frame-ancestors checks every ancestor, including the chat page itself.
        Some(host) => frame(
            Embed {
                parent: &host,
                ancestors: &app.chat_hosts.join(" "),
                chat: true,
            },
            &app.lesson,
            &draft.0,
            &package,
            true,
        ),
    })
}

/// Who embeds an exercise frame.
pub(crate) struct Embed<'a> {
    /// Origin of the direct parent, the only peer of frame messages.
    pub parent: &'a str,
    /// Source list for CSP frame-ancestors, which checks every ancestor.
    pub ancestors: &'a str,
    /// Inside an MCP Apps view. Chat hosts may sandbox the view without
    /// allow-forms, which nested frames inherit, so the frame emulates submit.
    pub chat: bool,
}

impl<'a> Embed<'a> {
    pub fn by(origin: &'a str) -> Self {
        Self {
            parent: origin,
            ancestors: origin,
            chat: false,
        }
    }
}

/// `libraries` is the origin that serves /lib/, normally the exercise host.
pub(crate) fn frame(
    embed: Embed,
    libraries: &str,
    title: &str,
    package: &Package,
    preview: bool,
) -> Response {
    let (policy, html) = frame_document(embed, libraries, title, package, preview);
    (
        [(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_str(&policy).unwrap(),
        )],
        Html(html),
    )
        .into_response()
}

/// The exercise frame as (Content-Security-Policy, HTML). The exercise runs
/// with full DOM access; the frame's opaque origin, its CSP without any
/// network access and the bootstrap in frame.js keep it from reaching out.
pub(crate) fn frame_document(
    embed: Embed,
    libraries: &str,
    title: &str,
    package: &Package,
    preview: bool,
) -> (String, String) {
    let nonce = token();
    let script = |json: String| json.replace('<', "\\u003c");
    let config = script(
        json!({
            "parent": embed.parent, "chat": embed.chat, "css": package.css, "source": package.script,
            "assets": package.assets, "nonce": nonce, "preview": preview
        })
        .to_string(),
    );
    let imports = script(crate::libs::import_map(libraries));
    let katex = if package.imports.iter().any(|name| name == "katex") {
        format!(
            r#"<link rel="stylesheet" href="{libraries}/lib/{}">"#,
            crate::libs::KATEX_CSS
        )
    } else {
        String::new()
    };
    let title = project::escape(title);
    let html = format!(
        r#"<!doctype html><html lang="de"><head><meta charset="utf-8">
    <meta name="viewport" content="width=device-width, initial-scale=1">
    <title>{title}</title>
    <style nonce="{nonce}">html{{color-scheme:light}}body{{margin:0;color:#22253b;font:1rem/1.55 system-ui,sans-serif}}main{{display:block}}[hidden]{{display:none!important}}img{{max-width:100%;height:auto}}input,button,select,textarea{{font:inherit}}</style>{katex}
    <script type="importmap" nonce="{nonce}">{imports}</script>
    <script nonce="{nonce}">const config = {config};{FRAME_JS}</script></head>
    <body><div id="thia-exercise">{}</div><p id="thia-error" role="alert" hidden>Die Übung konnte nicht ausgeführt werden.</p></body></html>"#,
        package.html
    );
    // Inline styles are harmless without any way out of the frame; d3 and KaTeX use them.
    // form-action blocks form navigation while submit events still fire.
    let policy = format!(
        "default-src 'none'; script-src 'nonce-{nonce}' {libraries}/lib/; style-src 'unsafe-inline' {libraries}/lib/; font-src {libraries}/lib/; img-src data: blob:; connect-src 'none'; worker-src 'none'; frame-src 'none'; object-src 'none'; media-src 'none'; manifest-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors {}; sandbox allow-scripts allow-forms",
        embed.ancestors
    );
    (policy, html)
}

type Lesson<T> = std::result::Result<T, StatusCode>;

fn current(app: &App, id: &str) -> Lesson<(String, bool, String, u32)> {
    let row = app.db.conn().query_row(
        "SELECT r.id, l.enabled, r.title, r.progress_version FROM links l JOIN revisions r ON r.id = l.revision WHERE l.id = ?1",
        [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    ).optional().map_err(|e| Error::internal(e).0)?.ok_or(StatusCode::NOT_FOUND)?;
    match row {
        (_, false, _, _) => Err(StatusCode::GONE),
        _ => Ok(row),
    }
}

async fn player(State(app): State<App>, Path(id): Path<String>) -> Response {
    let (revision, _, title, progress) = match current(&app, &id) {
        Ok(value) => value,
        Err(status) => return unavailable(status),
    };
    let title = project::escape(&title);
    let body = format!(
        r#"<main class="player" data-frame="/l/{id}/{revision}/frame" data-progress="thia:lesson:{id}:{progress}">
        <p id="status" role="status">Übung wird geladen …</p>
        <iframe id="activity" title="{title}" sandbox="allow-scripts allow-forms" hidden></iframe>
        <noscript>Bitte aktiviere JavaScript, um diese Übung zu öffnen.</noscript></main>
        <script src="/player.js" defer></script>"#
    );
    player_page(&title, &body).into_response()
}

fn player_page(title: &str, body: &str) -> impl IntoResponse {
    (
        [(
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; frame-src 'self'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'",
        )],
        Html(format!(
            r#"<!doctype html><html lang="de"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
        <title>{title}</title>{icons}<link rel="stylesheet" href="/player.css"></head><body>{body}</body></html>"#,
            icons = crate::brand::ICONS,
        )),
    )
}

fn unavailable(status: StatusCode) -> Response {
    let body = r#"<main class="unavailable"><h1>Übung nicht verfügbar</h1>
        <p>Bitte frage deine Lehrkraft nach einem gültigen Link.</p></main>"#;
    (status, player_page("Übung nicht verfügbar", body)).into_response()
}

async fn published_frame(
    State(app): State<App>,
    Path((id, revision)): Path<(String, String)>,
) -> Response {
    // Gate every frame request on the share link, including old revision URLs.
    let row = app
        .db
        .conn()
        .query_row(
            "SELECT l.enabled, r.title, r.package FROM links l
         JOIN revisions r ON r.draft = l.draft WHERE l.id = ?1 AND r.id = ?2",
            params![id, revision],
            |r| {
                Ok((
                    r.get::<_, bool>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            },
        )
        .optional();
    match row {
        Ok(Some((true, title, packed))) => match serde_json::from_str(&packed) {
            Ok(package) => frame(Embed::by(&app.lesson), &app.lesson, &title, &package, false),
            Err(e) => unavailable(Error::internal(e).0),
        },
        Ok(Some((false, _, _))) => unavailable(StatusCode::GONE),
        Ok(None) => unavailable(StatusCode::NOT_FOUND),
        Err(e) => unavailable(Error::internal(e).0),
    }
}

pub fn routes() -> Router<App> {
    Router::new()
        .route("/l/{id}", get(player))
        .route("/l/{id}/{revision}/frame", get(published_frame))
        .route("/preview/{id}", get(preview))
        .route(
            "/catalog/{id}/{revision}/frame",
            get(crate::catalog::preview),
        )
        .route("/lib/{*path}", get(crate::libs::serve))
        .route(
            "/player.js",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
                    PLAYER_JS,
                )
            }),
        )
        .route(
            "/player.css",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
                    concat!(
                        include_str!("../vendor/theadoc-brand/colors.css"),
                        include_str!("../web/player.css")
                    ),
                )
            }),
        )
}
