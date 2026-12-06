use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{
        Html, IntoResponse, Redirect, Response,
        sse::{Event, KeepAlive, Sse},
    },
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    App, Error, Result,
    auth::{self, Teacher},
    lesson, project,
};

pub fn page(title: &str, body: &str, script: &str) -> Html<String> {
    let icons = crate::brand::ICONS;
    Html(format!(
        r#"<!doctype html><html lang="de"><head><meta charset="utf-8">
    <meta name="viewport" content="width=device-width, initial-scale=1">
    <title>{title} · schule.theadoc</title>{icons}<script src="/origin.js"></script><link rel="stylesheet" href="/workshop.css"></head>
    <body>{body}{script}</body></html>"#
    ))
}

async fn index(State(app): State<App>, headers: HeaderMap) -> Result<Response> {
    if auth::signed_in(&app, &headers)?.is_none() {
        return Ok(auth::redirect_to_login("/workshop"));
    }
    Ok(page(
        "Workshop",
        r#"<div id="app"></div>"#,
        r#"<script src="/workshop.js" defer></script>"#,
    )
    .into_response())
}

pub(crate) fn page_csp(app: &App, callback: Option<&url::Url>) -> HeaderValue {
    let callback_source = callback
        .map(|url| format!(" {}", url.origin().ascii_serialization()))
        .unwrap_or_default();
    format!(
        "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; connect-src 'self'; frame-src {}; base-uri 'none'; frame-ancestors 'none'; form-action 'self'{callback_source}",
        app.lesson
    )
    .parse()
    .unwrap()
}

async fn csp(
    State(app): State<App>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let mut response = next.run(request).await;
    // Preserve the Origin header on same-origin form submissions.
    response
        .headers_mut()
        .insert(header::REFERRER_POLICY, "same-origin".parse().unwrap());
    response
        .headers_mut()
        .entry(header::CONTENT_SECURITY_POLICY)
        .or_insert_with(|| page_csp(&app, None));
    response
}

async fn drafts(State(app): State<App>, Teacher(teacher): Teacher) -> Result<Json<Value>> {
    let drafts = app.db.list(&teacher)?;
    let db = app.db.conn();
    let summaries = drafts
        .iter()
        .map(|draft| {
            let mut summary = json!(draft);
            summary["placements"] = json!(crate::catalog::draft_placements(&db, &draft.id)?);
            Ok(summary)
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(Json(json!(summaries)))
}

#[derive(Deserialize)]
struct NewDraft {
    title: String,
    topic: Option<String>,
}

async fn create(
    State(app): State<App>,
    Teacher(teacher): Teacher,
    headers: HeaderMap,
    Json(data): Json<NewDraft>,
) -> Result<impl IntoResponse> {
    auth::cookie_mutation(&app, &headers)?;
    Ok((
        StatusCode::CREATED,
        Json(json!({"id": app.db.create(&teacher, &data.title, "", data.topic.as_deref())?})),
    ))
}

async fn details(
    State(app): State<App>,
    Teacher(teacher): Teacher,
    Path(id): Path<String>,
) -> Result<Json<Value>> {
    let draft = app.db.draft(&teacher, &id)?;
    let link = app.db.link(&teacher, &id)?;
    let checked = project::bundle(&draft.files);
    Ok(Json(json!({
        "draft": draft,
        "curriculum": crate::catalog::draft_metadata(&app.db.conn(), &id)?,
        "link": link.map(|link| json!({
            "url": format!("{}/l/{}", app.lesson, link.id),
            "enabled": link.enabled,
            "version": link.draft_version,
        })),
        "preview": checked.is_ok().then(|| lesson::preview_url(&app, &id, draft.version)),
        "validation": checked.err(),
    })))
}

#[derive(Deserialize)]
struct Version {
    version: i64,
}

async fn publish(
    State(app): State<App>,
    Teacher(teacher): Teacher,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(data): Json<Version>,
) -> Result<Json<Value>> {
    auth::cookie_mutation(&app, &headers)?;
    let link = app.db.publish(&teacher, &id, data.version)?;
    Ok(Json(json!({"url": format!("{}/l/{link}", app.lesson)})))
}

async fn disable(
    State(app): State<App>,
    Teacher(teacher): Teacher,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<StatusCode> {
    auth::cookie_mutation(&app, &headers)?;
    app.db.disable(&teacher, &id)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Diagnostics {
    version: i64,
    message: String,
}

async fn diagnostics(
    State(app): State<App>,
    Teacher(teacher): Teacher,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(data): Json<Diagnostics>,
) -> Result<StatusCode> {
    auth::cookie_mutation(&app, &headers)?;
    if data.message.trim().is_empty() || data.message.chars().count() > 500 {
        return Err(Error::bad("Ungültige Vorschau-Diagnose."));
    }
    app.db
        .diagnostics(&teacher, &id, data.version, &data.message)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Server-sent events naming each draft of this teacher that changed, from the
/// workshop or over MCP. "resync" asks for a full reload after missed events.
async fn events(
    State(app): State<App>,
    Teacher(teacher): Teacher,
) -> Sse<impl futures_util::Stream<Item = std::result::Result<Event, std::convert::Infallible>>> {
    use tokio::sync::broadcast::error::RecvError;
    let changes = app.db.changes();
    let stream = futures_util::stream::unfold(changes, move |mut changes| {
        let teacher = teacher.clone();
        async move {
            loop {
                let event = match changes.recv().await {
                    Ok(change) if change.teacher == teacher => {
                        Event::default().event("draft").data(change.draft)
                    }
                    Ok(_) => continue,
                    Err(RecvError::Lagged(_)) => Event::default().event("resync").data(""),
                    Err(RecvError::Closed) => return None,
                };
                return Some((Ok(event), changes));
            }
        }
    });
    Sse::new(stream).keep_alive(KeepAlive::default())
}

pub fn routes() -> Router<App> {
    Router::new()
        .route("/", get(|| async { Redirect::to("/workshop") }))
        .route("/workshop", get(index))
        .route(
            "/workshop.js",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
                    // Bundled from web/workshop by build.rs.
                    include_str!(concat!(env!("OUT_DIR"), "/workshop.js")),
                )
            }),
        )
        // Mutations and preview frames only work on the configured origin. A tab
        // opened under another address (127.0.0.1 vs localhost, local vs tunnel)
        // moves there. Checked in the browser, so a proxy that rewrites Host
        // cannot cause a redirect loop.
        .route(
            "/origin.js",
            get(|State(app): State<App>| async move {
                let origin = serde_json::to_string(&app.teacher).unwrap();
                (
                    [
                        (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
                        (header::CACHE_CONTROL, "no-cache"),
                    ],
                    format!(
                        "if (location.origin !== {origin}) location.replace({origin} + location.pathname + location.search + location.hash);\n"
                    ),
                )
            }),
        )
        .route(
            "/workshop.css",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
                    // The shared palette first: workshop.css maps its tokens onto it.
                    concat!(
                        include_str!("../vendor/theadoc-brand/colors.css"),
                        include_str!("../web/workshop.css")
                    ),
                )
            }),
        )
        .route("/api/events", get(events))
        .route("/api/drafts", get(drafts).post(create))
        .route("/api/drafts/{id}", get(details))
        .route("/api/drafts/{id}/publish", post(publish))
        .route("/api/drafts/{id}/disable", post(disable))
        .route("/api/drafts/{id}/diagnostics", post(diagnostics))
        .route(
            "/api/connector",
            get(|State(app): State<App>, _: Teacher| async move {
                Json(json!({"url": format!("{}/mcp", app.teacher)}))
            }),
        )
}

pub fn with_csp(router: Router<App>, app: &App) -> Router<App> {
    router.layer(axum::middleware::from_fn_with_state(app.clone(), csp))
}
