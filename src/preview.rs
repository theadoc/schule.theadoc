//! Run a draft in the headless browser like the workshop preview does, try the
//! requested inputs, and report element states, runtime errors and a screenshot.
use std::{collections::HashMap, sync::Arc, time::Duration};

use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::{sync::watch, time::sleep};

use crate::{
    browser::{Browser, Connection, Events},
    lesson,
    project::Package,
};

// Names under .invalid never resolve; the browser only sees what `answer` serves.
const HOST: &str = "https://workshop.invalid";
const FRAME: &str = "https://lesson.invalid/frame";
const MAX_HEIGHT: u32 = 4000;

pub const MAX_ACTIONS: usize = 20;

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Action {
    action: Kind,
    id: String,
    #[serde(default)]
    value: Option<String>,
}

#[derive(Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Click,
    Fill,
    Submit,
}

impl Action {
    pub fn check(&self) -> Result<(), String> {
        match (self.action, &self.value) {
            (Kind::Fill, None) => Err(format!("fill „{}“ braucht value.", self.id)),
            (Kind::Click | Kind::Submit, Some(_)) => Err(format!(
                "click und submit nehmen kein value („{}“).",
                self.id
            )),
            _ => Ok(()),
        }
    }
    fn describe(&self) -> Value {
        let action = match self.action {
            Kind::Click => "click",
            Kind::Fill => "fill",
            Kind::Submit => "submit",
        };
        let mut step = json!({"action": action, "id": self.id});
        if let Some(value) = &self.value {
            step["value"] = value.as_str().into();
        }
        step
    }
}

pub struct Report {
    pub failure: Option<String>,
    pub details: Value,
    pub screenshot: String,
}

struct Page {
    connection: Arc<Connection>,
    page: String,
    frame: String,
    width: u32,
}

pub async fn run(
    browser: &Browser,
    title: &str,
    package: &Package,
    width: u32,
    actions: &[Action],
) -> Result<Report, String> {
    let (policy, frame) = lesson::frame_document(lesson::Embed::by(HOST), title, package, true);
    let routes = Arc::new(HashMap::from([
        (format!("{HOST}/"), (host_page(), None)),
        (FRAME.to_owned(), (frame, Some(policy))),
    ]));
    browser
        .with(|connection| async move {
            let context = connection
                .send(
                    None,
                    "Target.createBrowserContext",
                    json!({"disposeOnDetach": true}),
                )
                .await?["browserContextId"]
                .clone();
            let result = tokio::time::timeout(
                Duration::from_secs(25),
                session(&connection, &context, routes, width, actions),
            )
            .await
            .unwrap_or_else(|_| Err("Die Vorschau hat zu lange gebraucht.".into()));
            let _ = connection
                .send(
                    None,
                    "Target.disposeBrowserContext",
                    json!({"browserContextId": context}),
                )
                .await;
            result
        })
        .await
}

async fn session(
    connection: &Arc<Connection>,
    context: &Value,
    routes: Arc<HashMap<String, (String, Option<String>)>>,
    width: u32,
    actions: &[Action],
) -> Result<Report, String> {
    let target = connection
        .send(
            None,
            "Target.createTarget",
            json!({"url": "about:blank", "browserContextId": context}),
        )
        .await?["targetId"]
        .clone();
    let attached = connection
        .send(
            None,
            "Target.attachToTarget",
            json!({"targetId": target, "flatten": true}),
        )
        .await?;
    let page = attached["sessionId"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let (listener, events) = connection.subscribe(&page);
    let (frame_session, mut frame_ready) = watch::channel(None);
    let handler = tokio::spawn(answer(connection.clone(), events, routes, frame_session));
    let result = async {
        let page_session = Some(page.as_str());
        connection
            .send(
                page_session,
                "Fetch.enable",
                json!({"patterns": [{"urlPattern": "*"}]}),
            )
            .await?;
        connection
            .send(
                page_session,
                "Target.setAutoAttach",
                json!({"autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true}),
            )
            .await?;
        resize(connection, &page, width, 900).await?;
        connection
            .send(
                page_session,
                "Page.navigate",
                json!({"url": format!("{HOST}/")}),
            )
            .await?;
        let mut status = Value::Null;
        for _ in 0..80 {
            status = evaluate(connection, &page, "window.thiaState ?? null").await?;
            if status["status"].as_str().is_some_and(|s| s != "loading") {
                break;
            }
            sleep(Duration::from_millis(100)).await;
        }
        let frame = tokio::time::timeout(
            Duration::from_secs(2),
            frame_ready.wait_for(Option::is_some),
        )
        .await
        .ok()
        .and_then(Result::ok)
        .and_then(|frame| frame.clone())
        .ok_or("Der Übungsrahmen wurde nicht geladen.")?;
        let view = Page {
            connection: connection.clone(),
            page: page.clone(),
            frame,
            width,
        };
        drive(&view, status, actions).await
    }
    .await;
    handler.abort();
    connection.unsubscribe(&listener);
    result
}

async fn drive(view: &Page, status: Value, actions: &[Action]) -> Result<Report, String> {
    let mut failure = match status["status"].as_str() {
        Some("failed") => status["message"].as_str().map(str::to_owned),
        Some("running") => None,
        _ => Some("Das Skript reagiert beim Start nicht.".to_owned()),
    };
    let mut elements = snapshot(view).await?;
    let initial = elements.clone();
    let mut steps = Vec::new();
    for action in actions {
        let mut step = action.describe();
        if failure.is_some() {
            step["skipped"] = "Die Übung ist bereits mit einem Fehler stehen geblieben.".into();
            steps.push(step);
            continue;
        }
        let script = format!(
            "({ACT})({})",
            json!({"action": step["action"], "id": action.id, "value": action.value})
        );
        let problem = evaluate(&view.connection, &view.frame, &script).await?;
        let state = evaluate(&view.connection, &view.page, "window.thiaState").await?;
        if state["status"] == "failed" {
            failure = state["message"].as_str().map(str::to_owned);
            step["runtimeError"] = failure.clone().into();
        }
        let next = snapshot(view).await?;
        step["changed"] = changes(&elements, &next);
        elements = next;
        if let Some(problem) = problem.as_str() {
            step["error"] = problem.into();
            steps.push(step);
            break;
        }
        steps.push(step);
    }
    let screenshot = capture(view).await?;
    let mut details =
        json!({"running": failure.is_none(), "runtimeError": failure, "elements": initial});
    if !actions.is_empty() {
        details["steps"] = steps.into();
    }
    Ok(Report {
        failure,
        details,
        screenshot,
    })
}

/// Answer the browser's requests from memory and release attached targets.
async fn answer(
    connection: Arc<Connection>,
    mut events: Events,
    routes: Arc<HashMap<String, (String, Option<String>)>>,
    frame: watch::Sender<Option<String>>,
) {
    while let Some(event) = events.recv().await {
        let session = event["sessionId"].as_str();
        let params = &event["params"];
        match event["method"].as_str().unwrap_or_default() {
            "Fetch.requestPaused" => {
                let request = params["requestId"].clone();
                let url = params["request"]["url"].as_str().unwrap_or_default();
                let (method, reply) = match routes.get(url) {
                    Some((body, policy)) => {
                        let mut headers = vec![
                            json!({"name": "Content-Type", "value": "text/html; charset=utf-8"}),
                        ];
                        if let Some(policy) = policy {
                            headers
                                .push(json!({"name": "Content-Security-Policy", "value": policy}));
                        }
                        let body = STANDARD.encode(body);
                        (
                            "Fetch.fulfillRequest",
                            json!({"requestId": request, "responseCode": 200, "responseHeaders": headers, "body": body}),
                        )
                    }
                    None => (
                        "Fetch.failRequest",
                        json!({"requestId": request, "errorReason": "BlockedByClient"}),
                    ),
                };
                let _ = connection.send(session, method, reply).await;
            }
            "Target.attachedToTarget" => {
                let child = params["sessionId"].as_str();
                if params["targetInfo"]["type"] == "iframe" {
                    let patterns = json!({"patterns": [{"urlPattern": "*"}]});
                    let _ = connection.send(child, "Fetch.enable", patterns).await;
                    frame.send_replace(child.map(str::to_owned));
                }
                let _ = connection
                    .send(child, "Runtime.runIfWaitingForDebugger", json!({}))
                    .await;
            }
            _ => {}
        }
    }
}

async fn evaluate(
    connection: &Connection,
    session: &str,
    expression: &str,
) -> Result<Value, String> {
    let result = connection
        .send(
            Some(session),
            "Runtime.evaluate",
            json!({"expression": expression, "returnByValue": true, "awaitPromise": true}),
        )
        .await?;
    if let Some(exception) = result.get("exceptionDetails") {
        let text = exception["exception"]["description"]
            .as_str()
            .or(exception["text"].as_str());
        return Err(format!("Vorschau-Skript: {}", text.unwrap_or("Fehler")));
    }
    Ok(result["result"]["value"].clone())
}

async fn resize(
    connection: &Connection,
    page: &str,
    width: u32,
    height: u32,
) -> Result<(), String> {
    let metrics =
        json!({"width": width, "height": height, "deviceScaleFactor": 1, "mobile": false});
    connection
        .send(Some(page), "Emulation.setDeviceMetricsOverride", metrics)
        .await
        .map(drop)
}

async fn snapshot(view: &Page) -> Result<Value, String> {
    evaluate(&view.connection, &view.frame, SNAPSHOT).await
}

async fn capture(view: &Page) -> Result<String, String> {
    // The frame reports its body height, which leaves out collapsed margins.
    let height = evaluate(
        &view.connection,
        &view.frame,
        "document.documentElement.scrollHeight",
    )
    .await?;
    let height = (height.as_f64().unwrap_or(320.0).ceil() as u32).clamp(1, MAX_HEIGHT);
    let fit = format!("document.getElementById('frame').style.height = '{height}px'");
    evaluate(&view.connection, &view.page, &fit).await?;
    resize(&view.connection, &view.page, view.width, height).await?;
    let clip = json!({"x": 0, "y": 0, "width": view.width, "height": height, "scale": 1});
    let shot = view
        .connection
        .send(
            Some(&view.page),
            "Page.captureScreenshot",
            json!({"format": "png", "clip": clip}),
        )
        .await?;
    shot["data"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| "Kein Bildschirmfoto.".into())
}

/// Elements whose state differs from before, plus removed ones.
fn changes(before: &Value, after: &Value) -> Value {
    let empty = Vec::new();
    let before = before.as_array().unwrap_or(&empty);
    let after = after.as_array().unwrap_or(&empty);
    let mut changed: Vec<Value> = after
        .iter()
        .filter(|element| !before.contains(element))
        .cloned()
        .collect();
    for old in before {
        if !after.iter().any(|element| element["id"] == old["id"]) {
            changed.push(json!({"id": old["id"], "removed": true}));
        }
    }
    changed.into()
}

/// Plays the role of the workshop around the exercise frame.
fn host_page() -> String {
    format!(
        r#"<!doctype html><html lang="de"><head><meta charset="utf-8">
<style>html,body{{margin:0;background:#fff}}iframe{{display:block;border:0;width:100%;height:320px}}</style></head>
<body><iframe id="frame" title="Vorschau" sandbox="allow-scripts allow-forms"></iframe><script>
const frame = document.getElementById("frame");
window.thiaState = {{ status: "loading" }};
addEventListener("message", ({{ source, origin, data }}) => {{
  if (source !== frame.contentWindow || origin !== "null" || !data) return;
  if (data.type === "thia:ready") frame.contentWindow.postMessage({{ type: "thia:init", progress: null }}, "*");
  else if (data.type === "thia:running" && thiaState.status === "loading") thiaState = {{ status: "running" }};
  else if (data.type === "thia:failed" && thiaState.status !== "failed") thiaState = {{ status: "failed", message: String(data.message || "JavaScript-Fehler in der Vorschau.") }};
  else if (data.type === "thia:height" && Number.isFinite(data.height)) frame.style.height = Math.min({MAX_HEIGHT}, Math.ceil(data.height)) + "px";
}});
frame.src = "{FRAME}";
</script></body></html>"#
    )
}

/// Runs in the exercise frame; returns an error message or null after the page settles.
const ACT: &str = r#"async ({ action, id, value }) => {
  const root = document.getElementById("thia-exercise");
  const node = document.getElementById(id);
  if (!node || !root.contains(node)) return `Element „${id}“ gibt es nicht.`;
  if (!node.getClientRects().length) return `Element „${id}“ ist nicht sichtbar.`;
  if (node.disabled) return `Element „${id}“ ist deaktiviert.`;
  const settled = new Promise(resolve => {
    const done = () => { observer.disconnect(); clearTimeout(quiet); clearTimeout(limit); resolve(); };
    const observer = new MutationObserver(() => { clearTimeout(quiet); quiet = setTimeout(done, 400); });
    let quiet = setTimeout(done, 400);
    const limit = setTimeout(done, 3000);
    observer.observe(document.body, { subtree: true, childList: true, characterData: true, attributes: true });
  });
  if (action === "click") {
    node.click();
  } else if (action === "submit") {
    if (node.tagName !== "FORM") return `Element „${id}“ ist kein Formular.`;
    const invalid = node.querySelector(":invalid");
    if (invalid) {
      const field = invalid.id ? `„${invalid.id}“` : "ein Feld";
      const reason = invalid.validity.valueMissing ? "ist ein leeres Pflichtfeld" : `ist ungültig (${invalid.validationMessage})`;
      return `Formular „${id}“ wird nicht abgeschickt: ${field} ${reason}.`;
    }
    node.requestSubmit();
  } else {
    if (!node.matches("input:not([type=checkbox]):not([type=radio]):not([type=button]):not([type=submit]):not([type=reset]), select, textarea")) {
      return `Element „${id}“ ist kein Eingabefeld; für Kästchen und Knöpfe click verwenden.`;
    }
    if (node.readOnly) return `Element „${id}“ ist schreibgeschützt.`;
    node.value = value;
    if (node.value !== value) {
      await settled;
      return `Element „${id}“ hat „${value}“ nicht angenommen (jetzt „${node.value}“).`;
    }
    node.dispatchEvent(new Event("input", { bubbles: true }));
    node.dispatchEvent(new Event("change", { bubbles: true }));
  }
  await settled;
  return null;
}"#;

/// Runs in the exercise frame; describes every element with an ID.
const SNAPSHOT: &str = r##"Array.from(document.querySelectorAll("#thia-exercise [id]")).slice(0, 100).map(node => {
  const element = { id: node.id, tag: node.tagName.toLowerCase() };
  if (node.matches("input, select, textarea")) {
    if (node.type) element.type = node.type;
    if (node.type === "checkbox" || node.type === "radio") element.checked = node.checked;
    else element.value = node.value;
  } else {
    const text = node.textContent.replace(/\s+/g, " ").trim();
    if (text) element.text = text.length > 200 ? text.slice(0, 199) + "…" : text;
  }
  if (!node.getClientRects().length || getComputedStyle(node).visibility === "hidden") element.hidden = true;
  if (node.disabled) element.disabled = true;
  return element;
})"##;
