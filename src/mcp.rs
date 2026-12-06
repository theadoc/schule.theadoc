//! The Gestalts tool pattern over stateless Streamable HTTP. Each call carries a draft ID.
use axum::{
    Router,
    body::Bytes,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::post,
};
use serde_json::{Value, json};

use crate::{App, Error, Result, catalog, curriculum, db, lesson, oauth::Bearer, preview, project};

const PROTOCOLS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26"];
/// The MCP Apps view that shows the teacher the draft inside the chat.
const VIEW_URI: &str = "ui://thia/vorschau";
const VIEW_MIME: &str = "text/html;profile=mcp-app";
const VIEW_HTML: &str = include_str!("../web/chat.html");
const INSTRUCTIONS: &str = "Bearbeite interaktive Übungen auf Deutsch. Die Lehrkraft beschreibt die Übung im Chat. Finde den Entwurf mit list_drafts und lies mit open_draft die Schnittstelle. Schreibe die Projektdateien und rufe preview auf: Du siehst die Übung, kannst sie mit actions ausprobieren und erfährst Laufzeitfehler. Zeige sie der Lehrkraft danach mit show_preview. Ordne die Übung mit find_topics und set_placements passenden Einträgen des Kerncurriculums zu, nachdem die Lehrkraft deinem Vorschlag zugestimmt hat. Die Lehrkraft veröffentlicht im Workshop.";

fn tool(name: &str, description: &str, read_only: bool, fields: &[(&str, &str)]) -> Value {
    let mut properties = serde_json::Map::new();
    for &(name, kind) in fields {
        properties.insert(name.into(), json!({"type": kind}));
    }
    let required: Vec<_> = fields.iter().map(|(field, _)| field).collect();
    described(
        name,
        description,
        read_only,
        properties.into(),
        json!(required),
    )
}

fn described(
    name: &str,
    description: &str,
    read_only: bool,
    properties: Value,
    required: Value,
) -> Value {
    json!({
        "name": name, "description": description,
        "inputSchema": {
            "type": "object", "properties": properties, "additionalProperties": false,
            "required": required
        },
        "annotations": {"readOnlyHint": read_only, "openWorldHint": false}
    })
}

fn with_meta(mut tool: Value, meta: Value) -> Value {
    tool["_meta"] = meta;
    tool
}

/// The relevance scale with guidance, shared by tool descriptions and results.
fn scale() -> String {
    catalog::RELEVANCE
        .iter()
        .map(|(level, label, meaning)| format!("{level} = {label}: {meaning}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn placements(db: &rusqlite::Connection, draft: &str) -> Result<Value> {
    Ok(catalog::draft_relevance(db, draft)?
        .into_iter()
        .map(|(entry, level)| {
            json!({
                "entry": entry,
                "path": curriculum::breadcrumb(&entry),
                "relevance": level,
                "relevanceLabel": catalog::relevance_label(level),
            })
        })
        .collect())
}

fn topic(entry: &curriculum::Entry) -> Value {
    json!({
        "id": entry.id,
        "path": curriculum::breadcrumb(&entry.id),
        "subtopics": curriculum::children(&entry.id).count(),
        "selectable": entry.parent.is_some(),
    })
}

/// `mine` are the teacher's own curricula ("Meine Kerncurricula").
fn find_topics(args: &Value, mine: &[String]) -> Result<Value> {
    const LIMIT: usize = 40;
    let scope = args["scope"].as_str().filter(|s| !s.is_empty());
    if scope.is_some_and(|s| curriculum::edition(s).is_none()) {
        return Err(Error::bad(
            "Unbekannter Bereich. Lass scope weg, um die Lehrpläne zu sehen.",
        ));
    }
    let query = args["query"].as_str().unwrap_or_default().trim();
    if !query.is_empty() {
        let hits = curriculum::search(query, scope);
        return Ok(json!({
            "matches": hits.iter().take(LIMIT).map(|e| topic(e)).collect::<Vec<_>>(),
            "total": hits.len(),
            "hint": "Die Suche vergleicht Wortteile im Pfad. Findest du nichts, probiere einen Wortstamm (z. B. „bruch“ statt „Brüche“) oder blättere mit scope durch den Baum."
        }));
    }
    Ok(match scope {
        None => json!({
            "curricula": curriculum::editions().iter().map(|e| json!({
                "id": e.id, "name": e.name, "subject": e.subject, "state": e.state,
                "schoolType": e.school_type, "levels": e.levels, "label": e.label,
                "source": e.source, "mine": mine.contains(&e.id)
            })).collect::<Vec<_>>(),
            "hint": "mine: Die Lehrkraft hat diesen Lehrplan gewählt. Ordne zuerst dort zu; die Länder haben eigene Lehrpläne."
        }),
        Some(scope) => json!({
            "path": curriculum::breadcrumb(scope),
            "subtopics": curriculum::children(scope).map(topic).collect::<Vec<_>>()
        }),
    })
}

/// Schema of an [x, y] point in CSS pixels.
fn point(description: &str) -> Value {
    json!({"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2, "description": description})
}

fn tools() -> Value {
    let text = "string";
    let draft = ("draft", text);
    let path = ("path", text);
    let version = ("version", "integer");
    json!([
        tool("list_drafts", "Eigene Entwürfe auflisten.", true, &[]),
        described(
            "new_draft",
            "Einen leeren Entwurf anlegen. Optional hält brief fest, was die Lehrkraft im Chat beschrieben hat.",
            false,
            json!({"title": {"type": text}, "brief": {"type": text}}),
            json!(["title"])
        ),
        tool(
            "open_draft",
            "Dateiliste, aktuelle Versionsnummer, Übungsvertrag und einen eventuell hinterlegten Auftrag lesen.",
            true,
            &[draft]
        ),
        tool("read_file", "Eine Quelldatei lesen.", true, &[draft, path]),
        tool(
            "write_file",
            "Eine Datei anlegen oder ersetzen. Nutze die aktuelle Versionsnummer und übernimm die Nummer im Ergebnis.",
            false,
            &[draft, path, ("content", text), version]
        ),
        tool(
            "delete_file",
            "Eine Datei entfernen. Nutze die aktuelle Versionsnummer und übernimm die Nummer im Ergebnis.",
            false,
            &[draft, path, version]
        ),
        tool(
            "check",
            "Dateien prüfen und Laufzeitdiagnosen der aktuellen Workshop-Vorschau lesen.",
            true,
            &[draft]
        ),
        with_meta(
            tool(
                "show_preview",
                "Der Lehrkraft die aktuelle Fassung zum Ausprobieren direkt im Chat zeigen. Ohne Chat-Vorschau nennt das Ergebnis den Workshop. Gespeichert wird dort nichts; veröffentlicht wird im Workshop.",
                true,
                &[draft]
            ),
            json!({"ui": {"resourceUri": VIEW_URI}})
        ),
        with_meta(
            tool(
                "report_preview_error",
                "Nur für die Chat-Vorschau: einen Laufzeitfehler beim Entwurf speichern.",
                false,
                &[draft, version, ("message", text)]
            ),
            json!({"ui": {"visibility": ["app"]}})
        ),
        described(
            "preview",
            &format!(
                "Die aktuelle Fassung in einem echten Browser starten, wie in der Workshop-Vorschau. Liefert ein Bildschirmfoto, den Zustand aller Elemente mit ID und Laufzeitfehler. Optional führt actions bis zu {} Eingaben der Reihe nach aus: click klickt ein Element (auch Kästchen, Optionsfelder, Knöpfe und SVG-Elemente), mit at: [x, y] an eine Stelle in CSS-Pixeln relativ zur linken oberen Ecke des Elements, etwa in einer Zeichenfläche; fill trägt value in ein Text-, Zahl-, Auswahl- oder Textfeld ein; submit schickt ein Formular ab wie die Eingabetaste; drag zieht mit gedrückter Maus von from: [x, y] nach to: [x, y], beide relativ zum Element mit id (Zeigerereignisse wie beim Ziehen mit Finger oder Maus); key wählt das Element an und drückt die Taste value, z. B. ArrowRight, Enter oder ein Zeichen. Inhalte von canvas und WebGL zeigt nur das Bildschirmfoto. Jeder Schritt meldet, welche Elemente sich geändert haben; das Bildschirmfoto zeigt den Stand nach dem letzten Schritt. Jeder Aufruf beginnt ohne gespeicherten Fortschritt. Prüfe so richtige und falsche Antworten, bevor du der Lehrkraft die Übung mit show_preview zeigst. Laufzeitfehler werden wie in der Workshop-Vorschau beim Entwurf gespeichert.",
                preview::MAX_ACTIONS
            ),
            true,
            json!({
                "draft": {"type": "string"},
                "width": {"type": "integer", "minimum": 320, "maximum": 1280, "description": "Breite in CSS-Pixeln, Standard 800. 390 entspricht einem Smartphone."},
                "actions": {"type": "array", "maxItems": preview::MAX_ACTIONS, "items": {
                    "type": "object", "additionalProperties": false, "required": ["action", "id"],
                    "properties": {
                        "action": {"type": "string", "enum": ["click", "fill", "submit", "drag", "key"]},
                        "id": {"type": "string", "description": "ID des Elements aus index.html."},
                        "value": {"type": "string", "description": "Für fill der Text, für key die Taste."},
                        "at": point("Nur für click: Stelle relativ zum Element."),
                        "from": point("Nur für drag: Startpunkt relativ zum Element."),
                        "to": point("Nur für drag: Endpunkt relativ zum Element.")
                    }
                }}
            }),
            json!(["draft"])
        ),
        described(
            "find_topics",
            "Einträge der Kerncurricula und Rahmenlehrpläne finden. Ohne Argumente: die verfügbaren Lehrpläne, mit denen der Lehrkraft markiert. Mit scope (Lehrplan- oder Eintrags-ID) ohne query: die direkten Untereinträge. Mit query: Einträge, deren Pfad alle Wörter enthält, optional innerhalb von scope. Lies die Geschwister eines Treffers, bevor du dich festlegst; sie zeigen, wie fein der Lehrplan unterscheidet.",
            true,
            json!({
                "query": {"type": "string", "description": "Suchwörter, z. B. „bruch vergleich“."},
                "scope": {"type": "string", "description": "ID eines Lehrplans oder Eintrags."}
            }),
            json!([])
        ),
        described(
            "set_placements",
            &format!(
                "Die Lehrplanzuordnung eines Entwurfs vollständig ersetzen; eine leere Liste entfernt alle. Lege dich nicht allein fest: Schlage der Lehrkraft die Einträge mit Pfad, Passung und je einem Satz Begründung vor und rufe das Werkzeug erst nach ihrer Zustimmung auf, außer sie hat dich ausdrücklich gebeten, selbst zuzuordnen. Wähle die spezifischsten Einträge, die die Übung tatsächlich übt, meist ein bis drei; Jahrgangsstufen selbst sind nicht wählbar. Bloß vorausgesetztes Wissen ordnest du nicht zu. Passung: {} Im Zweifel 2. Die Lehrkraft sieht die Zuordnung im Workshop und wählt beim Veröffentlichen im Katalog selbst, welche Einträge öffentlich werden.",
                scale()
            ),
            false,
            json!({
                "draft": {"type": "string"},
                "placements": {"type": "array", "items": {
                    "type": "object", "additionalProperties": false, "required": ["entry", "relevance"],
                    "properties": {
                        "entry": {"type": "string", "description": "Eintrags-ID aus find_topics."},
                        "relevance": {"type": "integer", "enum": [1, 2, 3]}
                    }
                }}
            }),
            json!(["draft", "placements"])
        )
    ])
}

fn call(app: &App, owner: &str, params: &Value) -> Result<Value> {
    let name = params["name"].as_str().unwrap_or_default();
    let args = &params["arguments"];
    let field = |name: &str| {
        args[name]
            .as_str()
            .ok_or_else(|| Error::bad(format!("Textfeld fehlt: {name}")))
    };
    match name {
        "list_drafts" => return Ok(json!(app.db.list(owner)?)),
        "new_draft" => {
            return Ok(
                json!({"id": app.db.create(owner, field("title")?, args["brief"].as_str().unwrap_or(""), None)?, "version": 1}),
            );
        }
        "find_topics" => {
            let mine = crate::profile::load(&app.db.conn(), owner)?.editions;
            return find_topics(args, &mine);
        }
        "report_preview_error" => {
            let message: String = field("message")?.trim().chars().take(500).collect();
            if message.is_empty() {
                return Err(Error::bad("Textfeld fehlt: message"));
            }
            let version = args["version"]
                .as_i64()
                .ok_or_else(|| Error::bad("version: Ganzzahl erwartet."))?;
            app.db
                .diagnostics(owner, field("draft")?, version, &message)?;
            return Ok(json!({"ok": true}));
        }
        "open_draft" | "read_file" | "write_file" | "delete_file" | "check" => {}
        "set_placements" => {
            let id = field("draft")?;
            let list = serde_json::from_value(args["placements"].clone())
                .map_err(|_| Error::bad("placements: Liste aus {entry, relevance} erwartet."))?;
            catalog::save_placements(&mut app.db.conn(), owner, id, list)?;
            app.db.changed(owner, id);
            return Ok(json!({"placements": placements(&app.db.conn(), id)?}));
        }
        _ => return Err(Error::bad("Unbekanntes Werkzeug.")),
    }
    let id = field("draft")?;
    let mut draft = app.db.draft(owner, id)?;
    match name {
        "open_draft" => Ok(json!({
            "id": draft.id, "title": draft.title, "brief": draft.brief, "version": draft.version,
            "files": draft.files.keys().collect::<Vec<_>>(), "contract": project::CONTRACT, "previewError": draft.diagnostics,
            "placements": placements(&app.db.conn(), id)?, "relevanceScale": scale()
        })),
        "read_file" => {
            let path = field("path")?;
            let content = draft
                .files
                .get(path)
                .ok_or_else(|| Error::bad("Datei nicht gefunden."))?;
            Ok(json!({"path": path, "content": content, "version": draft.version}))
        }
        "write_file" | "delete_file" => {
            let path = field("path")?;
            if !project::valid_path(path) {
                return Err(Error::bad(
                    "Dateiname ist laut Übungsvertrag nicht erlaubt.",
                ));
            }
            if args["version"].as_i64() != Some(draft.version) {
                return Err(db::stale());
            }
            if name == "write_file" {
                draft.files.insert(path.into(), field("content")?.into());
                project::file_limits(&draft.files).map_err(Error::bad)?;
            } else if draft.files.remove(path).is_none() {
                return Err(Error::bad("Datei nicht gefunden."));
            }
            Ok(json!({"version": app.db.save_files(owner, id, draft.version, &draft.files)?}))
        }
        "check" => {
            let error = project::bundle(&draft.files).err();
            let ok = error.is_none() && draft.diagnostics.is_none();
            Ok(json!({
                "ok": ok, "version": draft.version, "validationError": error, "previewError": draft.diagnostics,
                "hint": "Mit preview ansehen und ausprobieren."
            }))
        }
        _ => unreachable!(),
    }
}

fn text(data: Value) -> Value {
    json!({"type": "text", "text": data.to_string()})
}

async fn run_preview(app: &App, owner: &str, args: &Value) -> Result<Vec<Value>> {
    let id = args["draft"]
        .as_str()
        .ok_or_else(|| Error::bad("Textfeld fehlt: draft"))?;
    let draft = app.db.draft(owner, id)?;
    let width = match &args["width"] {
        Value::Null => 800,
        width => width
            .as_u64()
            .filter(|width| (320..=1280).contains(width))
            .ok_or_else(|| Error::bad("width: Ganzzahl von 320 bis 1280 erwartet."))?
            as u32,
    };
    let actions: Vec<preview::Action> = match &args["actions"] {
        Value::Null => Vec::new(),
        actions => serde_json::from_value(actions.clone()).map_err(|_| {
            Error::bad("actions: Liste aus {action, id} mit value, at, from oder to erwartet.")
        })?,
    };
    if actions.len() > preview::MAX_ACTIONS {
        return Err(Error::bad(format!(
            "Höchstens {} actions pro Aufruf.",
            preview::MAX_ACTIONS
        )));
    }
    for action in &actions {
        action.check().map_err(Error::bad)?;
    }
    let package = match project::bundle(&draft.files) {
        Ok(package) => package,
        Err(error) => {
            return Ok(vec![text(
                json!({"ok": false, "version": draft.version, "validationError": error}),
            )]);
        }
    };
    let browser = app.browser.as_ref().ok_or_else(|| {
        Error::bad("Auf diesem Server ist keine Browser-Vorschau eingerichtet. Nutze check und bitte die Lehrkraft um ihre Vorschau.")
    })?;
    let report = preview::run(browser, &draft.title, &package, width, &actions)
        .await
        .map_err(|error| {
            eprintln!("Vorschau {id}: {error}");
            Error(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("Die Browser-Vorschau ist fehlgeschlagen: {error}"),
            )
        })?;
    if let Some(message) = &report.failure {
        app.db.diagnostics(owner, id, draft.version, message)?;
    }
    let mut details = report.details;
    details["ok"] = report.failure.is_none().into();
    details["version"] = draft.version.into();
    details["width"] = width.into();
    Ok(vec![
        text(details),
        json!({"type": "image", "data": report.screenshot, "mimeType": "image/png"}),
    ])
}

/// The model gets a short text; the view gets a signed frame URL in structuredContent.
fn show_preview(app: &App, owner: &str, args: &Value) -> Result<Value> {
    let id = args["draft"]
        .as_str()
        .ok_or_else(|| Error::bad("Textfeld fehlt: draft"))?;
    let draft = app.db.draft(owner, id)?;
    let workshop = format!("{}/workshop", app.teacher);
    let error = project::bundle(&draft.files).err();
    let (summary, view) = match error {
        Some(error) => (
            json!({"ok": false, "version": draft.version, "validationError": error}),
            json!({"draft": id, "title": draft.title, "version": draft.version, "validationError": error}),
        ),
        None => {
            let (url, expires) = lesson::preview_grant(app, id, draft.version);
            (
                json!({
                    "ok": true, "version": draft.version, "workshop": workshop,
                    "hint": "Die Lehrkraft sieht die Übung jetzt im Chat. Zeigt dein Chat keine Vorschau an, bitte sie, den Entwurf im Workshop zu öffnen. Laufzeitfehler aus der Chat-Vorschau erfährst du mit check."
                }),
                json!({"draft": id, "title": draft.title, "version": draft.version, "url": url, "expires": expires}),
            )
        }
    };
    Ok(json!({"content": [text(summary)], "structuredContent": view}))
}

fn resource(app: &App) -> Value {
    json!({
        "uri": VIEW_URI, "name": "Übungsvorschau", "mimeType": VIEW_MIME,
        "_meta": {"ui": {"csp": {"frameDomains": [app.lesson]}, "prefersBorder": true}}
    })
}

fn rpc_error(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

async fn rpc(State(app): State<App>, Bearer(owner): Bearer, body: Bytes) -> Response {
    let message: Value = match serde_json::from_slice(&body) {
        Ok(message) => message,
        Err(_) => {
            return axum::Json(rpc_error(&Value::Null, -32700, "Parse error")).into_response();
        }
    };
    let id = &message["id"];
    if message["jsonrpc"] != "2.0" || !message["method"].is_string() {
        return axum::Json(rpc_error(id, -32600, "Invalid Request")).into_response();
    }
    if message.get("id").is_none() {
        return StatusCode::ACCEPTED.into_response();
    }
    let params = &message["params"];
    let result = match message["method"].as_str().unwrap_or_default() {
        "initialize" => {
            let requested = params["protocolVersion"].as_str().unwrap_or_default();
            let protocol = if PROTOCOLS.contains(&requested) {
                requested
            } else {
                PROTOCOLS[0]
            };
            json!({
                "protocolVersion": protocol, "capabilities": {"tools": {}, "resources": {}},
                "serverInfo": {"name": "schule.theadoc", "version": env!("CARGO_PKG_VERSION")},
                "instructions": INSTRUCTIONS
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({"tools": tools()}),
        "resources/list" => json!({"resources": [resource(&app)]}),
        "resources/read" => {
            if params["uri"] != VIEW_URI {
                return axum::Json(rpc_error(id, -32002, "Resource not found")).into_response();
            }
            let mut contents = resource(&app);
            contents["text"] = VIEW_HTML.into();
            json!({"contents": [contents]})
        }
        "tools/call" => {
            let args = &params["arguments"];
            let outcome = match params["name"].as_str() {
                Some("preview") => run_preview(&app, &owner, args)
                    .await
                    .map(|content| json!({"content": content})),
                Some("show_preview") => show_preview(&app, &owner, args),
                _ => call(&app, &owner, params).map(|data| json!({"content": [text(data)]})),
            };
            outcome.unwrap_or_else(
                |error| json!({"isError": true, "content": [{"type": "text", "text": error.1}]}),
            )
        }
        _ => return axum::Json(rpc_error(id, -32601, "Method not found")).into_response(),
    };
    axum::Json(json!({"jsonrpc": "2.0", "id": id, "result": result})).into_response()
}

pub fn routes() -> Router<App> {
    Router::new().route("/mcp", post(rpc))
}
