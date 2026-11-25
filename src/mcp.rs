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

use crate::{App, Error, Result, db, oauth::Bearer, project};

const PROTOCOLS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26"];
const INSTRUCTIONS: &str = "Bearbeite interaktive Übungen auf Deutsch. Finde den Entwurf mit list_drafts und lies mit open_draft den Auftrag und die Schnittstelle. Schreibe die Projektdateien, rufe check auf und bitte die Lehrkraft um eine Vorschau. Die Lehrkraft veröffentlicht im Workshop.";

fn tool(name: &str, description: &str, read_only: bool, fields: &[(&str, &str)]) -> Value {
    let mut properties = serde_json::Map::new();
    for &(name, kind) in fields {
        properties.insert(name.into(), json!({"type": kind}));
    }
    json!({
        "name": name, "description": description,
        "inputSchema": {
            "type": "object", "properties": properties, "additionalProperties": false,
            "required": fields.iter().map(|(field, _)| field).collect::<Vec<_>>()
        },
        "annotations": {"readOnlyHint": read_only, "openWorldHint": false}
    })
}

fn tools() -> Value {
    let text = "string";
    let draft = ("draft", text);
    let path = ("path", text);
    let version = ("version", "integer");
    json!([
        tool("list_drafts", "Eigene Entwürfe auflisten.", true, &[]),
        tool(
            "new_draft",
            "Einen leeren Entwurf mit Titel und Auftrag anlegen.",
            false,
            &[("title", text), ("brief", text)]
        ),
        tool(
            "open_draft",
            "Auftrag, Dateiliste, aktuelle Versionsnummer und Übungsvertrag lesen.",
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
                json!({"id": app.db.create(owner, field("title")?, field("brief")?)?, "version": 1}),
            );
        }
        "open_draft" | "read_file" | "write_file" | "delete_file" | "check" => {}
        _ => return Err(Error::bad("Unbekanntes Werkzeug.")),
    }
    let id = field("draft")?;
    let mut draft = app.db.draft(owner, id)?;
    match name {
        "open_draft" => Ok(json!({
            "id": draft.id, "title": draft.title, "brief": draft.brief, "version": draft.version,
            "files": draft.files.keys().collect::<Vec<_>>(), "contract": project::CONTRACT, "previewError": draft.diagnostics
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
                "hint": "Laufzeit und Rückmeldung in der Workshop-Vorschau testen."
            }))
        }
        _ => unreachable!(),
    }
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
                "protocolVersion": protocol, "capabilities": {"tools": {}},
                "serverInfo": {"name": "thia-interaktiv", "version": env!("CARGO_PKG_VERSION")},
                "instructions": INSTRUCTIONS
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({"tools": tools()}),
        "tools/call" => match call(&app, &owner, params) {
            Ok(data) => json!({"content": [{"type": "text", "text": data.to_string()}]}),
            Err(error) => json!({"isError": true, "content": [{"type": "text", "text": error.1}]}),
        },
        _ => return axum::Json(rpc_error(id, -32601, "Method not found")).into_response(),
    };
    axum::Json(json!({"jsonrpc": "2.0", "id": id, "result": result})).into_response()
}

pub fn routes() -> Router<App> {
    Router::new().route("/mcp", post(rpc))
}
