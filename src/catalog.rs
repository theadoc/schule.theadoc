use axum::{
    Form, Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post, put},
};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use std::{
    collections::{HashMap, HashSet},
    fmt::Write,
};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    App, Error, Result,
    auth::{self, Teacher},
    curriculum, lesson,
    project::{self, escape},
    token, workshop,
};

pub fn initialize(db: &mut Connection) -> std::result::Result<(), Box<dyn std::error::Error>> {
    db.execute_batch(include_str!("catalog.sql"))?;
    for table in ["draft_curriculum_entries", "catalog_revision_entries"] {
        let present: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name='relevance')",
            [table],
            |r| r.get(0),
        )?;
        if !present {
            db.execute_batch(&format!(
                "ALTER TABLE {table} ADD COLUMN relevance INTEGER NOT NULL DEFAULT {DEFAULT_RELEVANCE} CHECK (relevance BETWEEN 1 AND 3)"
            ))?;
        }
    }
    curriculum::sync(db)?;
    Ok(())
}

/// How closely an exercise fits a curriculum entry it is placed on, as the
/// author judges it. Stored as 1–3; new placements start in the middle. The
/// author's level is meant to serve later as the prior of a Bayesian average
/// over other teachers' ratings.
pub const RELEVANCE: [(u8, &str, &str); 3] = [
    (
        3,
        "Kernthema",
        "Die Übung zielt genau auf diese Kompetenz; eine Lehrkraft würde sie gezielt dafür einsetzen.",
    ),
    (
        2,
        "Passt dazu",
        "Die Übung trainiert die Kompetenz deutlich mit, aber nur teilweise oder nicht als Schwerpunkt.",
    ),
    (
        1,
        "Am Rande",
        "Die Übung berührt das Thema nur nebenbei, etwa als Anwendung oder Kontext.",
    ),
];
pub const DEFAULT_RELEVANCE: u8 = 2;

pub fn relevance_label(level: u8) -> &'static str {
    RELEVANCE
        .iter()
        .find(|(l, ..)| *l == level)
        .map_or("", |(_, label, _)| label)
}

const fn default_relevance() -> u8 {
    DEFAULT_RELEVANCE
}

#[derive(Deserialize)]
pub struct Placement {
    pub entry: String,
    #[serde(default = "default_relevance")]
    pub relevance: u8,
}

/// Replaces a draft's placements. Year-group roots cannot be chosen; a repeated
/// entry keeps its last level.
pub fn save_placements(
    db: &mut Connection,
    teacher: &str,
    draft: &str,
    placements: Vec<Placement>,
) -> Result<()> {
    let placements: std::collections::BTreeMap<_, _> = placements
        .into_iter()
        .map(|p| (p.entry, p.relevance))
        .collect();
    if placements.values().any(|level| !(1..=3).contains(level)) {
        return Err(Error::bad("Die Passung muss 1, 2 oder 3 sein."));
    }
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    owned(&tx, teacher, draft)?;
    tx.execute(
        "DELETE FROM draft_curriculum_entries WHERE draft=?1",
        [draft],
    )?;
    for (entry, relevance) in placements {
        if tx.execute(
            "INSERT INTO draft_curriculum_entries SELECT ?1,id,?3 FROM curriculum_entries WHERE id=?2 AND parent IS NOT NULL",
            params![draft, entry, relevance],
        )? == 0
        {
            return Err(Error::bad(format!("Unbekannter Lehrplaneintrag: {entry}")));
        }
    }
    tx.commit()?;
    Ok(())
}

macro_rules! demo {
    ($slug:literal) => {
        (
            include_str!(concat!("../demos/", $slug, "/draft.json")),
            [
                (
                    "index.html",
                    include_str!(concat!("../demos/", $slug, "/index.html")),
                ),
                (
                    "exercise.js",
                    include_str!(concat!("../demos/", $slug, "/exercise.js")),
                ),
                (
                    "lesson.json",
                    include_str!(concat!("../demos/", $slug, "/lesson.json")),
                ),
                (
                    "style.css",
                    include_str!(concat!("../demos/", $slug, "/style.css")),
                ),
            ],
        )
    };
}
const DEMOS: [(&str, [(&str, &str); 4]); 3] =
    [demo!("runden"), demo!("brueche"), demo!("symmetrie")];
const DEMO_BYLINE: &str = "schule.theadoc";

#[derive(Deserialize)]
struct Demo {
    title: String,
    brief: String,
    entry: String,
    #[serde(default = "default_relevance")]
    relevance: u8,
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
                tx.execute(
                    "UPDATE drafts SET brief=?1 WHERE id=?2",
                    params![demo.brief, id],
                )?;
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
        tx.execute(
            "DELETE FROM draft_curriculum_entries WHERE draft=?1",
            [&draft],
        )?;
        if tx.execute(
            "INSERT INTO draft_curriculum_entries SELECT ?1,id,?3 FROM curriculum_entries WHERE id=?2",
            params![draft, demo.entry, demo.relevance],
        )? == 0
        {
            return Err(
                format!("{}: unbekannter Lehrplaneintrag {}", demo.title, demo.entry).into(),
            );
        }
        let revision = token();
        tx.execute(
            "INSERT INTO catalog_revisions SELECT ?1,id,title,brief,files,?2,?3 FROM drafts WHERE id=?4",
            params![revision, package, DEMO_BYLINE, draft],
        )?;
        tx.execute(
            "INSERT INTO catalog_revision_entries VALUES (?1,?2,?3)",
            params![revision, demo.entry, demo.relevance],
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

/// Number of distinct public listings placed on each edition or entry, or
/// anywhere below it. The empty key holds the total.
fn public_counts(db: &Connection) -> Result<HashMap<String, u32>> {
    let mut scopes: HashMap<String, HashSet<String>> = HashMap::new();
    let mut query = db.prepare(
        "SELECT l.id, p.entry FROM catalog_listings l
        JOIN catalog_revision_entries p ON p.revision=l.revision WHERE l.enabled=1",
    )?;
    for row in query.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (listing, entry) = row?;
        let scope = scopes.entry(listing).or_default();
        scope.insert(String::new());
        scope.extend(curriculum::ancestors(&entry).map(|e| e.id.clone()));
        scope.extend(curriculum::edition(&entry).map(|e| e.id.clone()));
    }
    let mut counts = HashMap::new();
    for scope in scopes.into_values().flatten() {
        *counts.entry(scope).or_default() += 1;
    }
    Ok(counts)
}

async fn topics(State(app): State<App>, Teacher(_): Teacher) -> Result<Json<Value>> {
    let counts = public_counts(&app.db.conn())?;
    Ok(Json(json!({
        "curricula": curriculum::editions(),
        "entries": curriculum::all(),
        "public": counts,
    })))
}

/// A draft's placements with their relevance, ordered by entry id.
pub fn draft_relevance(db: &Connection, id: &str) -> Result<Vec<(String, u8)>> {
    let mut query = db.prepare(
        "SELECT entry, relevance FROM draft_curriculum_entries WHERE draft=?1 ORDER BY entry",
    )?;
    Ok(query
        .query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn draft_placements(db: &Connection, id: &str) -> Result<Vec<String>> {
    Ok(draft_relevance(db, id)?
        .into_iter()
        .map(|(entry, _)| entry)
        .collect())
}

pub fn draft_metadata(db: &Connection, id: &str) -> Result<Value> {
    let relevance = draft_relevance(db, id)?;
    let placements: Vec<_> = relevance.iter().map(|(entry, _)| entry).collect();
    let relevance: serde_json::Map<_, _> = relevance
        .iter()
        .map(|(entry, level)| (entry.clone(), json!(level)))
        .collect();
    let listing = db
        .query_row(
            "SELECT id FROM catalog_listings WHERE draft=?1 AND enabled=1",
            [id],
            |r| r.get::<_, String>(0),
        )
        .optional()?;
    let source = db.query_row("SELECT r.byline FROM catalog_copies c JOIN catalog_revisions r ON r.id=c.source WHERE c.draft=?1", [id], |r| r.get::<_,String>(0)).optional()?;
    Ok(json!({"placements":placements,"relevance":relevance,"listing":listing,"source":source}))
}

#[derive(Deserialize)]
struct Placements {
    placements: Vec<Placement>,
}

async fn place(
    State(app): State<App>,
    Teacher(teacher): Teacher,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(data): Json<Placements>,
) -> Result<StatusCode> {
    auth::cookie_mutation(&app, &headers)?;
    save_placements(&mut app.db.conn(), &teacher, &id, data.placements)?;
    app.db.changed(&teacher, &id);
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Publish {
    version: i64,
    /// Replaces the profile's public name; omitted, the stored one is used.
    #[serde(default)]
    byline: Option<String>,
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
    if !data.consent {
        return Err(Error::bad(
            "Bestätige die Weiterverwendung durch andere Lehrkräfte.",
        ));
    }
    let byline = match &data.byline {
        Some(byline) => crate::profile::valid_byline(byline)?.to_owned(),
        None => crate::profile::load(&app.db.conn(), &teacher)?.byline,
    };
    if byline.is_empty() {
        return Err(Error::bad("Gib einen öffentlichen Namen an."));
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
    // The listing is found under the draft's Lehrplanthemen.
    if tx.execute(
        "INSERT INTO catalog_revision_entries SELECT ?1,entry,relevance FROM draft_curriculum_entries WHERE draft=?2",
        params![revision, id],
    )? == 0
    {
        return Err(Error::bad(
            "Ordne zuerst Lehrplanthemen zu, um die Übung im Katalog zu veröffentlichen.",
        ));
    }
    let listing: String = tx.query_row(
        "INSERT INTO catalog_listings VALUES (?1,?2,?3,1)
        ON CONFLICT(draft) DO UPDATE SET revision=excluded.revision,enabled=1 RETURNING id",
        params![token(), id, revision],
        |r| r.get(0),
    )?;
    if data.byline.is_some() {
        crate::profile::set_byline(&tx, &teacher, &byline)?;
    }
    tx.commit()?;
    drop(db);
    app.db.changed(&teacher, &id);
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
    db.execute(
        "UPDATE catalog_listings SET enabled=0 WHERE draft=?1",
        [&id],
    )?;
    drop(db);
    app.db.changed(&teacher, &id);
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
    let script = if body.contains("data-frame=") {
        r#"<script src="/catalog-preview.js" defer></script>"#
    } else {
        ""
    };
    let body = format!(
        r#"<header class="top"><a class="brand" href="/catalog">{wordmark}</a><nav><a href="/workshop">Werkstatt</a><a href="/catalog" aria-current="page">Übungskatalog</a><a href="/workshop?view=einstellungen">Einstellungen</a></nav></header><main class="page">{body}</main>"#,
        wordmark = crate::brand::WORDMARK.trim(),
    );
    workshop::page(&escape(title), &body, script).into_response()
}

#[derive(Deserialize)]
struct Filter {
    topic: Option<String>,
}

fn count_badge(counts: &HashMap<String, u32>, id: &str) -> String {
    match counts.get(id) {
        Some(n) => format!(r#" <span class="count" title="Öffentliche Übungen">{n}</span>"#),
        None => String::new(),
    }
}

fn current(selected: Option<&str>, id: &str) -> &'static str {
    if selected == Some(id) {
        r#" aria-current="page""#
    } else {
        ""
    }
}

/// Renders an edition's topic tree as nested links. Branches on the path to
/// the current filter start open; branches without public exercises are muted.
fn topic_tree(
    out: &mut String,
    parent: &str,
    counts: &HashMap<String, u32>,
    selected: Option<&str>,
) {
    out.push_str("<ul>");
    for entry in curriculum::children(parent) {
        let id = entry.id.as_str();
        let class = if counts.contains_key(id) {
            ""
        } else {
            r#" class="empty""#
        };
        let link = format!(
            r#"<a href="/catalog?topic={id}"{}>{}{}</a>"#,
            current(selected, id),
            escape(&entry.label),
            count_badge(counts, id)
        );
        if curriculum::children(id).next().is_some() {
            let open = if selected.is_some_and(|s| curriculum::within(s, id)) {
                " open"
            } else {
                ""
            };
            write!(out, "<li{class}><details{open}><summary>{link}</summary>").unwrap();
            topic_tree(out, id, counts, selected);
            out.push_str("</details></li>");
        } else {
            write!(out, "<li{class}>{link}</li>").unwrap();
        }
    }
    out.push_str("</ul>");
}

/// Compact tags for a set of placements: subject plus "5/6 · Lernbereich".
fn placement_tags(entries: &[String]) -> String {
    let mut seen = HashSet::new();
    let mut out = String::new();
    for id in entries {
        let (Some(edition), Some(path)) = (curriculum::edition(id), curriculum::breadcrumb(id))
        else {
            continue;
        };
        let mut chain: Vec<_> = curriculum::ancestors(id).collect();
        chain.reverse();
        let text = chain
            .iter()
            .take(2)
            .map(|e| e.short())
            .collect::<Vec<_>>()
            .join(" · ");
        if seen.insert(edition.name.clone()) {
            write!(
                out,
                r#"<span class="tag subject" data-subject="{}">{}</span>"#,
                escape(&edition.subject),
                escape(&edition.name)
            )
            .unwrap();
        }
        if seen.insert(text.clone()) {
            write!(
                out,
                r#"<span class="tag" title="{}">{}</span>"#,
                escape(&path),
                escape(&text)
            )
            .unwrap();
        }
    }
    out
}

async fn index(State(app): State<App>, Query(filter): Query<Filter>) -> Result<Response> {
    let db = app.db.conn();
    let counts = public_counts(&db)?;
    let selected = filter
        .topic
        .as_deref()
        .filter(|id| curriculum::edition(id).is_some());
    let mut body = String::from(
        r#"<div class="page-head"><h1>Übungskatalog</h1><p class="lede">Interaktive Übungen von Lehrkräften, geordnet nach Kerncurricula und Rahmenlehrplänen. Probiere sie aus und übernimm sie in deine Werkstatt.</p></div>
        <div class="catalog"><nav class="catalog-nav topic-tree" aria-label="Lehrplanthemen">"#,
    );
    write!(
        body,
        r#"<a class="scope" href="/catalog"{}>Alle Übungen{}</a>"#,
        if selected.is_none() {
            r#" aria-current="page""#
        } else {
            ""
        },
        count_badge(&counts, "")
    )
    .unwrap();
    for edition in curriculum::editions() {
        let id = edition.id.as_str();
        let open = if selected.is_none_or(|s| curriculum::within(s, id) || s == id) {
            " open"
        } else {
            ""
        };
        write!(
            body,
            r#"<details class="subject" data-subject="{subject}"{open}><summary><a href="/catalog?topic={id}"{current}>{name}{badge}</a></summary>"#,
            subject = escape(&edition.subject),
            name = escape(&edition.name),
            current = current(selected, id),
            badge = count_badge(&counts, id),
        )
        .unwrap();
        topic_tree(&mut body, id, &counts, selected);
        write!(
            body,
            r#"<p class="edition"><a href="{}" rel="noopener">{}</a></p></details>"#,
            escape(&edition.source),
            escape(&edition.label)
        )
        .unwrap();
    }
    body.push_str(r#"</nav><section class="results" aria-live="polite">"#);
    match selected {
        Some(id) => write!(
            body,
            r#"<h2>{}</h2>"#,
            escape(&curriculum::breadcrumb(id).unwrap_or_default())
        )
        .unwrap(),
        None => body.push_str("<h2>Alle Übungen</h2>"),
    }

    let mut placements: HashMap<String, Vec<(String, u8)>> = HashMap::new();
    let mut query = db.prepare(
        "SELECT l.id, p.entry, p.relevance FROM catalog_listings l
        JOIN catalog_revision_entries p ON p.revision=l.revision WHERE l.enabled=1 ORDER BY p.entry",
    )?;
    for row in query.query_map([], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get(2)?))
    })? {
        let (listing, entry, relevance) = row?;
        placements
            .entry(listing)
            .or_default()
            .push((entry, relevance));
    }
    let mut query = db.prepare(
        "SELECT l.id, r.title, r.byline FROM catalog_listings l
        JOIN catalog_revisions r ON r.id=l.revision WHERE l.enabled=1 ORDER BY r.title, l.id",
    )?;
    // Within a topic, exercises placed there with the closest fit come first;
    // ties keep alphabetical order.
    let mut listed = Vec::new();
    for row in query.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
        ))
    })? {
        let (id, title, byline) = row?;
        let placed = placements.remove(&id).unwrap_or_default();
        let best = placed
            .iter()
            .filter(|(e, _)| selected.is_none_or(|scope| curriculum::within(e, scope)))
            .map(|&(_, level)| level)
            .max();
        let Some(best) = best else { continue };
        let entries: Vec<String> = placed.into_iter().map(|(e, _)| e).collect();
        listed.push((best, id, title, byline, entries));
    }
    if selected.is_some() {
        listed.sort_by_key(|&(best, ..)| std::cmp::Reverse(best));
    }
    let mut cards = String::new();
    for (best, id, title, byline, entries) in listed {
        let fit = if selected.is_some() && best != DEFAULT_RELEVANCE {
            format!(
                r#" <span class="tag fit" data-level="{best}" title="Passung zu diesem Thema laut Autorin oder Autor">{}</span>"#,
                relevance_label(best)
            )
        } else {
            String::new()
        };
        write!(
            cards,
            r#"<li class="card"><a class="card-title" href="/catalog/{id}">{}</a><p class="byline">von {}</p><p class="tags">{}{fit}</p></li>"#,
            escape(&title),
            escape(&byline),
            placement_tags(&entries)
        )
        .unwrap();
    }
    if cards.is_empty() {
        body.push_str(r#"<p class="empty-state">Zu diesem Thema gibt es noch keine öffentlichen Übungen. Erstelle in deiner <a href="/workshop">Werkstatt</a> die erste.</p>"#);
    } else {
        write!(body, r#"<ul class="cards">{cards}</ul>"#).unwrap();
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
    let mut query =
        db.prepare("SELECT entry, relevance FROM catalog_revision_entries WHERE revision=?1")?;
    let mut placed = query
        .query_map([&revision], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, u8>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let order: HashMap<&str, usize> = curriculum::all()
        .into_iter()
        .enumerate()
        .map(|(i, e)| (e.id.as_str(), i))
        .collect();
    placed.sort_by_key(|(e, _)| order.get(e.as_str()).copied().unwrap_or(usize::MAX));
    let mut topics = String::new();
    for (entry, level) in &placed {
        if let Some(path) = curriculum::breadcrumb(entry) {
            write!(
                topics,
                r#"<li><a href="/catalog?topic={entry}">{}</a> <span class="tag fit" data-level="{level}">{}</span></li>"#,
                escape(&path),
                relevance_label(*level)
            )
            .unwrap();
        }
    }
    let entries: Vec<String> = placed.into_iter().map(|(e, _)| e).collect();
    let mut sources = String::new();
    for edition in curriculum::editions() {
        if entries.iter().any(|e| curriculum::within(e, &edition.id)) {
            write!(
                sources,
                r#"<a href="{}" rel="noopener">{}</a> "#,
                escape(&edition.source),
                escape(&edition.label)
            )
            .unwrap();
        }
    }
    let action = if signed_in {
        format!(
            r#"<form action="/catalog/{id}/copy" method="post"><input type="hidden" name="revision" value="{revision}"><button>In meine Werkstatt übernehmen</button></form>"#
        )
    } else {
        format!(
            r#"<a class="button" href="/login?next=/catalog/{id}">Anmelden und in meine Werkstatt übernehmen</a>"#
        )
    };
    Ok(page(
        &title,
        &format!(
            r#"<p class="crumbs"><a href="/catalog">Übungskatalog</a></p>
        <div class="detail"><div class="page-head"><h1>{}</h1><p class="byline">von {}</p><p class="tags">{}</p></div>{action}</div>
        <section class="panel"><h2>Lehrplanthemen</h2><ul class="topics">{topics}</ul><p class="edition">{sources}</p></section>
        <section class="panel preview"><h2>Übung ausprobieren</h2><div data-frame="{}/catalog/{id}/{revision}/frame"><p id="status" role="status">Übung wird geladen …</p><iframe id="activity" title="Übung ausprobieren" sandbox="allow-scripts allow-forms" hidden></iframe></div></section>"#,
            escape(&title),
            escape(&byline),
            placement_tags(&entries),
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
    tx.execute("INSERT INTO draft_curriculum_entries SELECT ?1,entry,relevance FROM catalog_revision_entries WHERE revision=?2",params![draft,revision])?;
    tx.execute(
        "INSERT INTO catalog_copies VALUES (?1,?2)",
        params![draft, revision],
    )?;
    tx.commit()?;
    drop(db);
    app.db.changed(&teacher, &draft);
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
    let mut response = lesson::frame(
        lesson::Embed::by(&app.teacher),
        &app.lesson,
        &title,
        &package,
        true,
    );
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
