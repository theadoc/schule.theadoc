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

macro_rules! demo {
    ($slug:literal) => {
        (
            include_str!(concat!("../demos/", $slug, "/draft.json")),
            [
                ("index.html", include_str!(concat!("../demos/", $slug, "/index.html"))),
                ("exercise.js", include_str!(concat!("../demos/", $slug, "/exercise.js"))),
                ("lesson.json", include_str!(concat!("../demos/", $slug, "/lesson.json"))),
            ],
        )
    };
}
const DEMOS: [(&str, [(&str, &str); 3]); 3] = [demo!("runden"), demo!("brueche"), demo!("symmetrie")];
const DEMO_BYLINE: &str = "Thia Interaktiv";

#[derive(Deserialize)]
struct Demo {
    title: String,
    brief: String,
    entry: String,
}

/// Creates or updates the bundled demo drafts for a teacher, tags them and
/// lists them in the catalog. Running it again replaces the listed revision.
pub fn seed_demos(
    db: &mut Connection,
    email: &str,
) -> std::result::Result<Vec<String>, Box<dyn std::error::Error>> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let teacher: String = tx
        .query_row(
            "SELECT id FROM teachers WHERE email=?1",
            [email.trim().to_lowercase()],
            |r| r.get(0),
        )
        .optional()?
        .ok_or("Kein Lehrkraftkonto mit dieser E-Mail-Adresse. Lege es zuerst mit `teacher` an.")?;
    let mut seeded = Vec::new();
    for (metadata, files) in DEMOS {
        let demo: Demo = serde_json::from_str(metadata)?;
        let files: crate::db::Files = files
            .into_iter()
            .map(|(name, body)| (name.to_string(), body.to_string()))
            .collect();
        let package = project::bundle(&files).map_err(|e| format!("{}: {e}", demo.title))?;
        let files = serde_json::to_string(&files)?;
        let package = serde_json::to_string(&package)?;
        let existing: Option<(String, String)> = tx
            .query_row(
                "SELECT id, files FROM drafts WHERE teacher=?1 AND title=?2",
                params![teacher, demo.title],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let draft = match existing {
            Some((id, old)) => {
                if old != files {
                    tx.execute(
                        "UPDATE drafts SET files=?1, version=version+1, diagnostics=NULL WHERE id=?2",
                        params![files, id],
                    )?;
                }
                tx.execute("UPDATE drafts SET brief=?1 WHERE id=?2", params![demo.brief, id])?;
                id
            }
            None => {
                let id = token();
                tx.execute(
                    "INSERT INTO drafts (id, teacher, title, brief, files) VALUES (?1,?2,?3,?4,?5)",
                    params![id, teacher, demo.title, demo.brief, files],
                )?;
                id
            }
        };
        tx.execute("DELETE FROM draft_curriculum_entries WHERE draft=?1", [&draft])?;
        if tx.execute(
            "INSERT INTO draft_curriculum_entries SELECT ?1,id FROM curriculum_entries WHERE id=?2",
            params![draft, demo.entry],
        )? == 0
        {
            return Err(format!("{}: unbekannter Lehrplaneintrag {}", demo.title, demo.entry).into());
        }
        let revision = token();
        tx.execute(
            "INSERT INTO catalog_revisions SELECT ?1,id,title,brief,files,?2,?3 FROM drafts WHERE id=?4",
            params![revision, package, DEMO_BYLINE, draft],
        )?;
        tx.execute(
            "INSERT INTO catalog_revision_entries VALUES (?1,?2)",
            params![revision, demo.entry],
        )?;
        let listing: String = tx.query_row(
            "INSERT INTO catalog_listings VALUES (?1,?2,?3,1)
            ON CONFLICT(draft) DO UPDATE SET revision=excluded.revision,enabled=1 RETURNING id",
            params![token(), draft, revision],
            |r| r.get(0),
        )?;
        seeded.push(format!("{} → /catalog/{listing}", demo.title));
    }
    tx.commit()?;
    Ok(seeded)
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

/// Number of distinct public listings placed on each entry or anywhere below it.
fn public_counts(db: &Connection) -> Result<std::collections::HashMap<String, u32>> {
    let mut query = db.prepare(
        "WITH RECURSIVE up(entry, ancestor) AS (
            SELECT id, id FROM curriculum_entries
            UNION ALL SELECT u.entry, e.parent FROM up u
            JOIN curriculum_entries e ON e.id=u.ancestor WHERE e.parent IS NOT NULL)
        SELECT u.ancestor, COUNT(DISTINCT l.id) FROM catalog_listings l
        JOIN catalog_revision_entries p ON p.revision=l.revision
        JOIN up u ON u.entry=p.entry
        WHERE l.enabled=1 GROUP BY u.ancestor",
    )?;
    Ok(query
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

async fn topics(State(app): State<App>, Teacher(_): Teacher) -> Result<Json<Value>> {
    let db = app.db.conn();
    Ok(Json(
        json!({"label": EDITION_LABEL, "entries": entries(&db)?, "public": public_counts(&db)?}),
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

/// Renders the curriculum as nested, collapsible links. Branches that contain
/// public exercises or the current filter start open; empty ones are muted.
fn topic_tree(
    tree: &[Entry],
    counts: &std::collections::HashMap<String, u32>,
    selected: Option<&str>,
) -> String {
    use std::fmt::Write;
    let mut children: std::collections::HashMap<Option<&str>, Vec<&Entry>> =
        std::collections::HashMap::new();
    for entry in tree {
        children.entry(entry.parent.as_deref()).or_default().push(entry);
    }
    let parents: std::collections::HashMap<&str, Option<&str>> = tree
        .iter()
        .map(|e| (e.id.as_str(), e.parent.as_deref()))
        .collect();
    let mut trail = std::collections::HashSet::new();
    let mut cursor = selected.filter(|id| parents.contains_key(id));
    while let Some(id) = cursor {
        trail.insert(id);
        cursor = parents[id];
    }
    fn render(
        out: &mut String,
        parent: Option<&str>,
        children: &std::collections::HashMap<Option<&str>, Vec<&Entry>>,
        counts: &std::collections::HashMap<String, u32>,
        trail: &std::collections::HashSet<&str>,
        selected: Option<&str>,
    ) {
        out.push_str("<ul>");
        for entry in children.get(&parent).into_iter().flatten() {
            let id = entry.id.as_str();
            let count = counts.get(id).copied().unwrap_or(0);
            let class = if count == 0 { " class=\"empty\"" } else { "" };
            let current = if selected == Some(id) { r#" aria-current="page""# } else { "" };
            let badge = if count > 0 {
                format!(r#" <span class="count" title="Öffentliche Übungen">{count}</span>"#)
            } else {
                String::new()
            };
            let link = format!(
                r#"<a href="/catalog?topic={id}"{current}>{}{badge}</a>"#,
                project::escape(&entry.label)
            );
            if children.contains_key(&Some(id)) {
                let open = if count > 0 || trail.contains(id) { " open" } else { "" };
                write!(out, "<li{class}><details{open}><summary>{link}</summary>").unwrap();
                render(out, Some(id), children, counts, trail, selected);
                out.push_str("</details></li>");
            } else {
                write!(out, "<li{class}>{link}</li>").unwrap();
            }
        }
        out.push_str("</ul>");
    }
    let mut out = String::new();
    render(&mut out, None, &children, counts, &trail, selected);
    out
}

async fn index(State(app): State<App>, Query(filter): Query<Filter>) -> Result<Response> {
    use std::fmt::Write;
    let db = app.db.conn();
    let tree = entries(&db)?;
    let names = breadcrumbs(&tree);
    let counts = public_counts(&db)?;
    let topic = filter
        .topic
        .as_deref()
        .filter(|id| names.contains_key(id));
    let mut body = format!(
        r#"<h1>Übungskatalog</h1><div class="catalog"><nav class="topic-tree" aria-label="Lehrplanthemen">
        <p class="edition">{EDITION_LABEL}</p><p><a href="/catalog"{}>Alle Themen</a></p>{}
        <p><a href="{SOURCE}">Quelle des Kerncurriculums</a></p></nav><section>"#,
        if topic.is_none() { r#" aria-current="page""# } else { "" },
        topic_tree(&tree, &counts, topic)
    );
    match topic {
        Some(id) => write!(body, "<h2>{}</h2>", project::escape(&names[id])).unwrap(),
        None => body.push_str("<h2>Alle Übungen</h2>"),
    }
    body.push_str("<ul>");
    let mut query = db.prepare("WITH RECURSIVE topics(id) AS (
        SELECT id FROM curriculum_entries WHERE id=?1 UNION ALL
        SELECT e.id FROM curriculum_entries e JOIN topics t ON e.parent=t.id)
        SELECT l.id,r.title,r.byline FROM catalog_listings l JOIN catalog_revisions r ON r.id=l.revision
        WHERE l.enabled=1 AND (NULLIF(?1,'') IS NULL OR EXISTS(
            SELECT 1 FROM catalog_revision_entries p JOIN topics t ON t.id=p.entry WHERE p.revision=r.id))
        ORDER BY r.title,l.id")?;
    let mut empty = true;
    for item in query.query_map([topic], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
        ))
    })? {
        let (id, title, byline) = item?;
        empty = false;
        write!(
            body,
            r#"<li><a href="/catalog/{id}">{}</a> · {}</li>"#,
            project::escape(&title),
            project::escape(&byline)
        )
        .unwrap();
    }
    body.push_str("</ul>");
    if empty {
        body.push_str("<p>Zu diesem Thema gibt es noch keine öffentlichen Übungen.</p>");
    }
    body.push_str("</section></div>");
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
