use axum::{
    Form, Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post, put},
};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    App, Error, Result,
    auth::{self, Teacher},
    lesson, project, token, workshop,
};

const EDITION: &str = "de-ni-gym-mathe-2015";
const EDITION_LABEL: &str =
    "Niedersachsen · Mathematik · Gymnasium 5–10 · 2015 · Lernbereiche (Kapitel 3.3)";
const SOURCE: &str = "https://cuvo.nibis.de/index.php?p=detail_view&docid=1779";

#[derive(Deserialize, Serialize)]
struct Entry {
    id: String,
    parent: Option<String>,
    position: u32,
    label: String,
}

pub fn initialize(db: &mut Connection) -> std::result::Result<(), Box<dyn std::error::Error>> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute_batch(include_str!("catalog.sql"))?;
    tx.execute("INSERT OR IGNORE INTO curricula VALUES ('de-ni-gym-mathe', 'Kerncurriculum Mathematik', 'Niedersächsisches Kultusministerium', 'DE-NI', 'Mathematik', 'Gymnasium')", [])?;
    tx.execute(
        "INSERT OR IGNORE INTO curriculum_editions VALUES (?1, 'de-ni-gym-mathe', ?2, ?3)",
        params![EDITION, EDITION_LABEL, SOURCE],
    )?;
    let entries: Vec<Entry> =
        serde_json::from_str(include_str!("../curricula/de-ni-gym-mathe-2015.json"))?;
    for e in entries {
        tx.execute(
            "INSERT OR IGNORE INTO curriculum_entries VALUES (?1, ?2, ?3, ?4, ?5)",
            params![e.id, EDITION, e.parent, e.position, e.label],
        )?;
    }
    tx.commit()?;
    Ok(())
}

fn entries(db: &Connection) -> Result<Vec<Entry>> {
    let mut query = db.prepare(
        "WITH RECURSIVE tree AS (
        SELECT *, printf('%08d', position) AS path FROM curriculum_entries WHERE parent IS NULL
        UNION ALL SELECT e.*, t.path || '/' || printf('%08d', e.position)
        FROM curriculum_entries e JOIN tree t ON e.parent=t.id)
        SELECT id,parent,position,label FROM tree ORDER BY edition,path",
    )?;
    Ok(query
        .query_map([], |r| {
            Ok(Entry {
                id: r.get(0)?,
                parent: r.get(1)?,
                position: r.get(2)?,
                label: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

fn owned(db: &Connection, teacher: &str, id: &str) -> Result<()> {
    if db
        .query_row(
            "SELECT 1 FROM drafts WHERE id=?1 AND teacher=?2",
            params![id, teacher],
            |_| Ok(()),
        )
        .optional()?
        .is_none()
    {
        return Err(Error::missing());
    }
    Ok(())
}

async fn topics(State(app): State<App>, Teacher(_): Teacher) -> Result<Json<Value>> {
    let db = app.db.conn();
    Ok(Json(
        json!({"label": EDITION_LABEL, "entries": entries(&db)?}),
    ))
}

pub fn draft_placements(db: &Connection, id: &str) -> Result<Vec<String>> {
    let mut query =
        db.prepare("SELECT entry FROM draft_curriculum_entries WHERE draft=?1 ORDER BY entry")?;
    Ok(query
        .query_map([id], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn draft_metadata(db: &Connection, id: &str) -> Result<Value> {
    let placements = draft_placements(db, id)?;
    let listing = db
        .query_row(
            "SELECT id FROM catalog_listings WHERE draft=?1 AND enabled=1",
            [id],
            |r| r.get::<_, String>(0),
        )
        .optional()?;
    let source = db.query_row("SELECT r.byline FROM catalog_copies c JOIN catalog_revisions r ON r.id=c.source WHERE c.draft=?1", [id], |r| r.get::<_,String>(0)).optional()?;
    Ok(json!({"placements":placements,"listing":listing,"source":source}))
}

#[derive(Deserialize)]
struct Placements {
    entries: Vec<String>,
}

async fn place(
    State(app): State<App>,
    Teacher(teacher): Teacher,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(data): Json<Placements>,
) -> Result<StatusCode> {
    auth::cookie_mutation(&app, &headers)?;
    let mut db = app.db.conn();
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    owned(&tx, &teacher, &id)?;
    tx.execute("DELETE FROM draft_curriculum_entries WHERE draft=?1", [&id])?;
    for entry in data
        .entries
        .into_iter()
        .collect::<std::collections::BTreeSet<_>>()
    {
        if tx.execute(
            "INSERT INTO draft_curriculum_entries SELECT ?1,id FROM curriculum_entries WHERE id=?2",
            params![id, entry],
        )? == 0
        {
            return Err(Error::bad("Unbekannter Lehrplaneintrag."));
        }
    }
    tx.commit()?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Publish {
    version: i64,
    entries: Vec<String>,
    byline: String,
    consent: bool,
}

async fn publish(
    State(app): State<App>,
    Teacher(teacher): Teacher,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(data): Json<Publish>,
) -> Result<Json<Value>> {
    auth::cookie_mutation(&app, &headers)?;
    let byline = data.byline.trim();
    if !data.consent || data.entries.is_empty() || byline.is_empty() || byline.chars().count() > 100
    {
        return Err(Error::bad(
            "Wähle Themen, gib einen öffentlichen Namen an und bestätige die Weiterverwendung.",
        ));
    }
    let draft = app.db.draft(&teacher, &id)?;
    let changed = || Error::conflict("Der Entwurf wurde geändert. Bitte prüfe ihn erneut.");
    if draft.version != data.version {
        return Err(changed());
    }
    let package = project::bundle(&draft.files).map_err(Error::bad)?;
    let package = serde_json::to_string(&package).map_err(Error::internal)?;
    let mut db = app.db.conn();
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let (version, diagnostics): (i64, Option<String>) = tx.query_row(
        "SELECT version,diagnostics FROM drafts WHERE id=?1 AND teacher=?2",
        params![id, teacher],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    if version != data.version {
        return Err(changed());
    }
    if let Some(message) = diagnostics {
        return Err(Error::bad(message));
    }
    let revision = token();
    tx.execute("INSERT INTO catalog_revisions SELECT ?1,id,title,brief,files,?2,?3 FROM drafts WHERE id=?4",
        params![revision,package,byline,id])?;
    for entry in data
        .entries
        .into_iter()
        .collect::<std::collections::BTreeSet<_>>()
    {
        if tx.execute("INSERT INTO catalog_revision_entries SELECT ?1,entry FROM draft_curriculum_entries WHERE draft=?2 AND entry=?3",
            params![revision,id,entry])? == 0 {
            return Err(Error::bad("Speichere die ausgewählten Themen zuerst im Entwurf."));
        }
    }
    let listing: String = tx.query_row(
        "INSERT INTO catalog_listings VALUES (?1,?2,?3,1)
        ON CONFLICT(draft) DO UPDATE SET revision=excluded.revision,enabled=1 RETURNING id",
        params![token(), id, revision],
        |r| r.get(0),
    )?;
    tx.commit()?;
    Ok(Json(json!({"id":listing})))
}

async fn withdraw(
    State(app): State<App>,
    Teacher(teacher): Teacher,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<StatusCode> {
    auth::cookie_mutation(&app, &headers)?;
    let db = app.db.conn();
    owned(&db, &teacher, &id)?;
    db.execute("UPDATE catalog_listings SET enabled=0 WHERE draft=?1", [id])?;
    Ok(StatusCode::NO_CONTENT)
}

fn active(db: &Connection, id: &str) -> Result<String> {
    db.query_row(
        "SELECT revision FROM catalog_listings WHERE id=?1 AND enabled=1",
        [id],
        |r| r.get(0),
    )
    .optional()?
    .ok_or_else(Error::missing)
}

fn page(title: &str, body: &str) -> Response {
    workshop::page(&project::escape(title),&format!(r#"<header class="top"><a href="/catalog">Übungskatalog</a><a href="/workshop">Meine Werkstatt</a></header><main class="work">{body}</main>"#),if body.contains("data-frame=") { r#"<script src="/catalog-preview.js" defer></script>"# } else { "" }).into_response()
}

fn breadcrumbs(tree: &[Entry]) -> std::collections::HashMap<&str, String> {
    let mut names = std::collections::HashMap::new();
    for entry in tree {
        let name = entry
            .parent
            .as_deref()
            .and_then(|p| names.get(p))
            .map_or_else(|| entry.label.clone(), |p| format!("{p} › {}", entry.label));
        names.insert(entry.id.as_str(), name);
    }
    names
}

#[derive(Deserialize)]
struct Filter {
    topic: Option<String>,
}

async fn index(State(app): State<App>, Query(filter): Query<Filter>) -> Result<Response> {
    use std::fmt::Write;
    let db = app.db.conn();
    let tree = entries(&db)?;
    let names = breadcrumbs(&tree);
    let mut body = format!(
        r#"<h1>Übungskatalog</h1><form action="/catalog"><label>{EDITION_LABEL}
        <select name="topic"><option value="">Alle Themen</option>"#
    );
    for e in &tree {
        let selected = if filter.topic.as_deref() == Some(&e.id) {
            " selected"
        } else {
            ""
        };
        write!(
            body,
            r#"<option value="{}"{selected}>{}</option>"#,
            e.id,
            project::escape(&names[e.id.as_str()])
        )
        .unwrap();
    }
    write!(body,r#"</select></label><button>Filtern</button></form><p><a href="{SOURCE}">Quelle des Kerncurriculums</a></p><ul>"#).unwrap();
    let mut query = db.prepare("WITH RECURSIVE topics(id) AS (
        SELECT id FROM curriculum_entries WHERE id=?1 UNION ALL
        SELECT e.id FROM curriculum_entries e JOIN topics t ON e.parent=t.id)
        SELECT l.id,r.title,r.byline FROM catalog_listings l JOIN catalog_revisions r ON r.id=l.revision
        WHERE l.enabled=1 AND (NULLIF(?1,'') IS NULL OR EXISTS(
            SELECT 1 FROM catalog_revision_entries p JOIN topics t ON t.id=p.entry WHERE p.revision=r.id))
        ORDER BY r.title,l.id")?;
    for item in query.query_map([filter.topic], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
        ))
    })? {
        let (id, title, byline) = item?;
        write!(
            body,
            r#"<li><a href="/catalog/{id}">{}</a> · {}</li>"#,
            project::escape(&title),
            project::escape(&byline)
        )
        .unwrap();
    }
    body.push_str("</ul>");
    Ok(page("Übungskatalog", &body))
}

async fn detail(
    State(app): State<App>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Response> {
    let signed_in = auth::signed_in(&app, &headers)?.is_some();
    let db = app.db.conn();
    let revision = active(&db, &id)?;
    let (title, byline): (String, String) = db.query_row(
        "SELECT title,byline FROM catalog_revisions WHERE id=?1",
        [&revision],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let tree = entries(&db)?;
    let names = breadcrumbs(&tree);
    let mut topics =
        db.prepare("SELECT entry FROM catalog_revision_entries WHERE revision=?1 ORDER BY entry")?;
    let mut placements = String::new();
    for entry in topics.query_map([&revision], |r| r.get::<_, String>(0))? {
        let entry = entry?;
        placements.push_str(&format!(
            r#"<li><a href="/catalog?topic={entry}">{}</a></li>"#,
            project::escape(&names[entry.as_str()])
        ));
    }
    let action = if signed_in {
        format!(
            r#"<form action="/catalog/{id}/copy" method="post"><input type="hidden" name="revision" value="{revision}"><button>In meine Werkstatt übernehmen</button></form>"#
        )
    } else {
        format!(
            r#"<a href="/login?next=/catalog/{id}">Anmelden und in meine Werkstatt übernehmen</a>"#
        )
    };
    Ok(page(
        &title,
        &format!(
            r#"<h1>{}</h1><p>Von {}</p><p>{EDITION_LABEL}</p><ul>{placements}</ul>{action}
        <section class="preview"><h2>Übung ausprobieren</h2><div data-frame="{}/catalog/{id}/{revision}/frame"><p id="status" role="status">Übung wird geladen …</p><iframe id="activity" title="Übung ausprobieren" sandbox="allow-scripts allow-forms" hidden></iframe></div></section>"#,
            project::escape(&title),
            project::escape(&byline),
            app.lesson
        ),
    ))
}

#[derive(Deserialize)]
struct CopyRequest {
    revision: String,
}

async fn copy(
    State(app): State<App>,
    Teacher(teacher): Teacher,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(data): Form<CopyRequest>,
) -> Result<Response> {
    auth::cookie_mutation(&app, &headers)?;
    let mut db = app.db.conn();
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let revision = active(&tx, &id)?;
    if revision != data.revision {
        let body = format!(
            r#"<h1>Diese Übung wurde aktualisiert</h1><p><a href="/catalog/{id}">Aktuellen Stand ansehen und Übernahme bestätigen</a></p>"#
        );
        return Ok((StatusCode::CONFLICT, page("Übung aktualisiert", &body)).into_response());
    }
    let draft = token();
    tx.execute("INSERT INTO drafts (id,teacher,title,brief,files) SELECT ?1,?2,title,brief,files FROM catalog_revisions WHERE id=?3",params![draft,teacher,revision])?;
    tx.execute("INSERT INTO draft_curriculum_entries SELECT ?1,entry FROM catalog_revision_entries WHERE revision=?2",params![draft,revision])?;
    tx.execute(
        "INSERT INTO catalog_copies VALUES (?1,?2)",
        params![draft, revision],
    )?;
    tx.commit()?;
    Ok(Redirect::to(&format!("/workshop?draft={draft}")).into_response())
}

pub async fn preview(
    State(app): State<App>,
    Path((id, revision)): Path<(String, String)>,
) -> Result<Response> {
    let db = app.db.conn();
    if active(&db, &id)? != revision {
        return Err(Error::missing());
    }
    let (title, package): (String, String) = db.query_row(
        "SELECT title,package FROM catalog_revisions WHERE id=?1",
        [revision],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let package = serde_json::from_str(&package).map_err(Error::internal)?;
    let mut response = lesson::frame(&app.teacher, &title, &package, true);
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    Ok(response)
}

pub fn routes() -> Router<App> {
    Router::new()
        .route(
            "/catalog-preview.js",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
                    include_str!("../web/player.js"),
                )
            }),
        )
        .route("/catalog", get(index))
        .route("/catalog/{id}", get(detail))
        .route("/catalog/{id}/copy", post(copy))
        .route("/api/curriculum", get(topics))
        .route("/api/drafts/{id}/placements", put(place))
        .route("/api/drafts/{id}/catalog", post(publish).delete(withdraw))
}
