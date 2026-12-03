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
const LESSON: &str = "https://lesson.invalid";
const FRAME: &str = "https://lesson.invalid/frame";
const MAX_HEIGHT: u32 = 4000;

pub const MAX_ACTIONS: usize = 20;

/// A point in CSS pixels relative to the top left corner of an element.
type Point = [f64; 2];

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Action {
    action: Kind,
    id: String,
    #[serde(default)]
    value: Option<String>,
    #[serde(default)]
    at: Option<Point>,
    #[serde(default)]
    from: Option<Point>,
    #[serde(default)]
    to: Option<Point>,
}

#[derive(Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Click,
    Fill,
    Submit,
    Drag,
    Key,
}

/// Named keys `key` accepts besides single characters, with their key codes.
const KEYS: &[(&str, i64)] = &[
    ("ArrowLeft", 37),
    ("ArrowUp", 38),
    ("ArrowRight", 39),
    ("ArrowDown", 40),
    ("Enter", 13),
    ("Escape", 27),
    ("Tab", 9),
    ("Backspace", 8),
    ("Delete", 46),
    ("Home", 36),
    ("End", 35),
    ("PageUp", 33),
    ("PageDown", 34),
    (" ", 32),
];

impl Action {
    pub fn check(&self) -> Result<(), String> {
        let id = &self.id;
        let value = self.value.is_some();
        let points = (self.at.is_some(), self.from.is_some(), self.to.is_some());
        let fine = match self.action {
            Kind::Fill => value && points == (false, false, false),
            Kind::Click => !value && !points.1 && !points.2,
            Kind::Submit => !value && points == (false, false, false),
            Kind::Drag => !value && points == (false, true, true),
            Kind::Key => {
                let key = self.value.as_deref().unwrap_or_default();
                (key.chars().count() == 1 || KEYS.iter().any(|(name, _)| *name == key))
                    && points == (false, false, false)
            }
        };
        let finite = [self.at, self.from, self.to]
            .into_iter()
            .flatten()
            .all(|[x, y]| x.is_finite() && y.is_finite());
        if fine && finite {
            return Ok(());
        }
        Err(match self.action {
            Kind::Fill => format!("fill „{id}“ braucht value und keine Koordinaten."),
            Kind::Click => format!("click „{id}“ nimmt höchstens at: [x, y]."),
            Kind::Submit => format!("submit „{id}“ nimmt keine weiteren Angaben."),
            Kind::Drag => format!("drag „{id}“ braucht from: [x, y] und to: [x, y]."),
            Kind::Key => format!(
                "key „{id}“ braucht als value ein Zeichen oder eine dieser Tasten: {}.",
                KEYS.iter()
                    .map(|(name, _)| if *name == " " {
                        "Leertaste (\" \")"
                    } else {
                        name
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        })
    }
    fn describe(&self) -> Value {
        let action = match self.action {
            Kind::Click => "click",
            Kind::Fill => "fill",
            Kind::Submit => "submit",
            Kind::Drag => "drag",
            Kind::Key => "key",
        };
        let mut step = json!({"action": action, "id": self.id});
        if let Some(value) = &self.value {
            step["value"] = value.as_str().into();
        }
        for (name, point) in [("at", self.at), ("from", self.from), ("to", self.to)] {
            if let Some(point) = point {
                step[name] = json!(point);
            }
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
}

pub async fn run(
    browser: &Browser,
    title: &str,
    package: &Package,
    width: u32,
    actions: &[Action],
) -> Result<Report, String> {
    let (policy, frame) =
        lesson::frame_document(lesson::Embed::by(HOST), LESSON, title, package, true);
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
        // Headless pages are never focused; key actions need a focused element.
        connection
            .send(
                page_session,
                "Emulation.setFocusEmulationEnabled",
                json!({"enabled": true}),
            )
            .await?;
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
        let acted = act(view, action).await;
        // An exercise that navigates away takes its frame target with it.
        let mut state = evaluate(&view.connection, &view.page, "window.thiaState").await?;
        if acted.is_err() {
            for _ in 0..10 {
                if state["status"] == "failed" {
                    break;
                }
                sleep(Duration::from_millis(100)).await;
                state = evaluate(&view.connection, &view.page, "window.thiaState").await?;
            }
        }
        if state["status"] == "failed" {
            failure = state["message"].as_str().map(str::to_owned);
            step["runtimeError"] = failure.clone().into();
        }
        let problem = match acted {
            Ok(problem) => problem,
            Err(_) if failure.is_some() => {
                steps.push(step);
                break;
            }
            Err(error) => return Err(error),
        };
        let next = match snapshot(view).await {
            Ok(next) => next,
            Err(_) if failure.is_some() => {
                steps.push(step);
                break;
            }
            Err(error) => return Err(error),
        };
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

/// Performs one action and returns a problem for the agent, if any.
async fn act(view: &Page, action: &Action) -> Result<Value, String> {
    let pointer = match action.action {
        Kind::Drag => true,
        // Clicks without coordinates on HTML elements keep element.click(),
        // which also reaches elements a sticky header covers.
        Kind::Click => {
            let script = format!(
                "(() => {{ const node = document.getElementById({}); return !(node instanceof HTMLElement); }})()",
                json!(action.id)
            );
            action.at.is_some() || evaluate(&view.connection, &view.frame, &script).await? == true
        }
        _ => false,
    };
    if action.action == Kind::Key {
        return press(view, action).await;
    }
    if !pointer {
        let script = format!(
            "({ACT})({})",
            json!({"action": action.describe()["action"], "id": action.id, "value": action.value})
        );
        return evaluate(&view.connection, &view.frame, &script).await;
    }
    let target = format!("({TARGET})({})", json!(action.id));
    let rect = evaluate(&view.connection, &view.frame, &target).await?;
    if let Some(problem) = rect.as_str() {
        return Ok(problem.into());
    }
    let size = [
        rect["width"].as_f64().unwrap_or(0.0),
        rect["height"].as_f64().unwrap_or(0.0),
    ];
    let (start, end) = match action.action {
        Kind::Drag => (action.from.unwrap(), action.to.unwrap()),
        _ => {
            let at = action.at.unwrap_or([size[0] / 2.0, size[1] / 2.0]);
            (at, at)
        }
    };
    let element = [
        rect["x"].as_f64().unwrap_or(0.0),
        rect["y"].as_f64().unwrap_or(0.0),
    ];
    // The host page grows with the exercise; scroll the start point into view.
    let scroll = format!(
        "(() => {{ const frame = document.getElementById('frame'); scrollTo(0, Math.max(0, frame.offsetTop + {} - innerHeight / 2)); const r = frame.getBoundingClientRect(); return [r.left, r.top]; }})()",
        element[1] + start[1]
    );
    let origin = evaluate(&view.connection, &view.page, &scroll).await?;
    let origin = [
        origin[0].as_f64().unwrap_or(0.0),
        origin[1].as_f64().unwrap_or(0.0),
    ];
    let page = |[x, y]: Point| [origin[0] + element[0] + x, origin[1] + element[1] + y];
    let mouse = |kind: &'static str, [x, y]: Point, buttons: i64| json!({"type": kind, "x": x, "y": y, "button": if kind == "mouseMoved" && buttons == 0 { "none" } else { "left" }, "buttons": buttons, "clickCount": 1, "pointerType": "mouse"});
    // Watch for changes before the input, wait for them after it.
    let watch = format!("void (window.thiaSettled = ({SETTLE})())");
    evaluate(&view.connection, &view.frame, &watch).await?;
    let send = |params: Value| {
        view.connection
            .send(Some(&view.page), "Input.dispatchMouseEvent", params)
    };
    send(mouse("mouseMoved", page(start), 0)).await?;
    send(mouse("mousePressed", page(start), 1)).await?;
    if action.action == Kind::Drag {
        for step in 1..=10 {
            let t = f64::from(step) / 10.0;
            let point = [
                start[0] + (end[0] - start[0]) * t,
                start[1] + (end[1] - start[1]) * t,
            ];
            send(mouse("mouseMoved", page(point), 1)).await?;
        }
    }
    send(mouse("mouseReleased", page(end), 0)).await?;
    evaluate(&view.connection, &view.frame, "window.thiaSettled").await?;
    Ok(Value::Null)
}

/// Focuses the element and presses one key.
async fn press(view: &Page, action: &Action) -> Result<Value, String> {
    let find = format!(
        "(() => {{ const node = document.getElementById({0}); if (!node || !document.getElementById('thia-exercise').contains(node)) return `Element „${{{0}}}“ gibt es nicht.`; return node.tabIndex < 0 && !node.isContentEditable ? `Element „${{{0}}}“ lässt sich nicht anwählen; gib ihm tabindex=\"0\".` : null; }})()",
        json!(action.id)
    );
    let problem = evaluate(&view.connection, &view.frame, &find).await?;
    if !problem.is_null() {
        return Ok(problem);
    }
    // Script focus into a cross-origin frame needs user activation; DevTools does not.
    let node = view
        .connection
        .send(
            Some(&view.frame),
            "Runtime.evaluate",
            json!({"expression": format!("document.getElementById({})", json!(action.id))}),
        )
        .await?;
    view.connection
        .send(
            Some(&view.frame),
            "DOM.focus",
            json!({"objectId": node["result"]["objectId"]}),
        )
        .await?;
    let key = action.value.as_deref().unwrap_or_default();
    let code = KEYS
        .iter()
        .find(|(name, _)| *name == key)
        .map(|(_, code)| *code);
    let mut down = json!({"type": "keyDown", "key": key});
    if let Some(code) = code {
        down["windowsVirtualKeyCode"] = code.into();
        down["code"] = if key == " " {
            "Space".into()
        } else {
            key.into()
        };
    }
    if code.is_none() || key == " " || key == "Enter" {
        down["text"] = if key == "Enter" {
            "\r".into()
        } else {
            key.into()
        };
    }
    // Watch for changes before the input, wait for them after it.
    let watch = format!("void (window.thiaSettled = ({SETTLE})())");
    evaluate(&view.connection, &view.frame, &watch).await?;
    let send = |params: Value| {
        view.connection
            .send(Some(&view.page), "Input.dispatchKeyEvent", params)
    };
    send(down.clone()).await?;
    down["type"] = "keyUp".into();
    down.as_object_mut().unwrap().remove("text");
    send(down).await?;
    evaluate(&view.connection, &view.frame, "window.thiaSettled").await?;
    Ok(Value::Null)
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
                let library = url
                    .strip_prefix(LESSON)
                    .and_then(|path| path.strip_prefix("/lib/"))
                    .and_then(crate::libs::file);
                let page = routes.get(url).map(|(body, policy)| {
                    let mut headers =
                        vec![json!({"name": "Content-Type", "value": "text/html; charset=utf-8"})];
                    if let Some(policy) = policy {
                        headers.push(json!({"name": "Content-Security-Policy", "value": policy}));
                    }
                    (headers, body.as_bytes())
                });
                let library = library.map(|(kind, bytes)| {
                    let headers = vec![
                        json!({"name": "Content-Type", "value": kind}),
                        json!({"name": "Access-Control-Allow-Origin", "value": "*"}),
                    ];
                    (headers, bytes)
                });
                let (method, reply) = match page.or(library) {
                    Some((headers, body)) => (
                        "Fetch.fulfillRequest",
                        json!({"requestId": request, "responseCode": 200, "responseHeaders": headers, "body": STANDARD.encode(body)}),
                    ),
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
    let shot = view
        .connection
        .send(
            Some(&view.page),
            "Page.captureScreenshot",
            json!({"format": "png"}),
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
// Only the exercise's own document loads once; a second load means it navigated away.
let loads = 0;
frame.addEventListener("load", () => {{
  if (++loads >= 2) thiaState = {{ status: "failed", message: "Die Übung hat versucht, ihre Seite zu verlassen, und wurde beendet." }};
}});
frame.src = "{FRAME}";
</script></body></html>"#
    )
}

/// Runs in the exercise frame; resolves 400 ms after the last DOM change, at most after 3 s.
const SETTLE: &str = r#"() => new Promise(resolve => {
  const done = () => { observer.disconnect(); clearTimeout(quiet); clearTimeout(limit); resolve(null); };
  const observer = new MutationObserver(() => { clearTimeout(quiet); quiet = setTimeout(done, 400); });
  let quiet = setTimeout(done, 400);
  const limit = setTimeout(done, 3000);
  observer.observe(document.body, { subtree: true, childList: true, characterData: true, attributes: true });
})"#;

/// Runs in the exercise frame; the element's box, or a problem as text.
const TARGET: &str = r#"id => {
  const root = document.getElementById("thia-exercise");
  const node = document.getElementById(id);
  if (!node || !root.contains(node)) return `Element „${id}“ gibt es nicht.`;
  const rect = node.getBoundingClientRect();
  if (!rect.width && !rect.height) return `Element „${id}“ ist nicht sichtbar.`;
  if (node.disabled) return `Element „${id}“ ist deaktiviert.`;
  return { x: rect.left, y: rect.top, width: rect.width, height: rect.height };
}"#;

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
  const label = node.getAttribute("aria-label");
  if (label) element.label = label;
  if (!node.getClientRects().length || getComputedStyle(node).visibility === "hidden") element.hidden = true;
  if (node.disabled) element.disabled = true;
  return element;
})"##;
