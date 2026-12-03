use std::collections::{BTreeMap, HashSet};

use base64::{Engine, engine::general_purpose::STANDARD};
use dom_query::{Document, NodeRef};
use oxc_allocator::Allocator;
use oxc_ast::ast::{
    ComputedMemberExpression, Expression, ImportExpression, StaticMemberExpression, StringLiteral,
    TemplateElement,
};
use oxc_ast_visit::{Visit, walk};
use oxc_parser::Parser;
use oxc_semantic::SemanticBuilder;
use oxc_span::SourceType;
use serde::{Deserialize, Serialize};

use crate::db::Files;

pub const CONTRACT: &str = include_str!("../web/contract.md");

const MAX_PROJECT: usize = 512 * 1024;
const MAX_FILES: usize = 32;

/// Elements that load, navigate or run code. Scripts come only from exercise.js.
const DENIED_TAGS: &[&str] = &[
    "script", "iframe", "frame", "frameset", "object", "embed", "applet", "base", "meta", "link",
    "a", "area", "portal", "style", "noscript", "template", "audio", "video", "source", "track",
];
/// Attributes that navigate or load something other than an asset.
const DENIED_ATTRIBUTES: &[&str] = &[
    "action",
    "formaction",
    "srcset",
    "imagesrcset",
    "poster",
    "background",
    "ping",
    "srcdoc",
    "codebase",
    "archive",
    "data",
    "manifest",
    "http-equiv",
];
/// Globals that navigate, open windows or talk to the network.
const DENIED_GLOBALS: &[&str] = &[
    "location",
    "open",
    "top",
    "parent",
    "opener",
    "fetch",
    "XMLHttpRequest",
    "WebSocket",
    "WebTransport",
    "EventSource",
    "Worker",
    "SharedWorker",
    "RTCPeerConnection",
    "webkitRTCPeerConnection",
    "RTCDataChannel",
    "importScripts",
    "eval",
    "Function",
];
const GLOBAL_OBJECTS: &[&str] = &[
    "window",
    "self",
    "globalThis",
    "document",
    "navigator",
    "frames",
];
const VOID: &[&str] = &["br", "hr", "img", "input", "wbr", "col"];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Manifest {
    progress_version: u32,
}

#[derive(Serialize, Deserialize)]
pub struct Package {
    pub html: String,
    pub css: String,
    pub script: String,
    pub progress_version: u32,
    /// Library specifiers exercise.js imports, see `crate::libs`.
    pub imports: Vec<String>,
    /// Image assets by path, as data URLs, for `thia.asset`.
    pub assets: BTreeMap<String, String>,
}

fn image_mime(path: &str) -> Option<&'static str> {
    let name = path.strip_prefix("assets/")?;
    let (stem, extension) = name.rsplit_once('.')?;
    if stem.is_empty()
        || stem.len() > 80
        || !stem
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
    {
        return None;
    }
    match extension {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        "gif" => Some("image/gif"),
        _ => None,
    }
}

pub fn valid_path(path: &str) -> bool {
    matches!(
        path,
        "index.html" | "style.css" | "exercise.js" | "lesson.json"
    ) || image_mime(path).is_some()
}

pub fn file_limits(files: &Files) -> Result<(), String> {
    if files.len() > MAX_FILES || files.values().map(String::len).sum::<usize>() > MAX_PROJECT {
        return Err("Das Projekt darf bis zu 32 Dateien und insgesamt 512 KiB enthalten.".into());
    }
    Ok(())
}

pub fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

pub fn bundle(files: &Files) -> Result<Package, String> {
    let required = |path: &str| {
        files
            .get(path)
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| format!("{path} fehlt oder ist leer."))
    };
    let source = required("index.html")?;
    let script = required("exercise.js")?;
    let manifest: Manifest = serde_json::from_str(required("lesson.json")?).map_err(|_| {
        "lesson.json braucht eine positive Ganzzahl als progressVersion.".to_owned()
    })?;
    if manifest.progress_version == 0 {
        return Err("progressVersion muss größer als 0 sein.".into());
    }

    let imports = check_script(script)?;

    let mut assets = BTreeMap::new();
    for (path, value) in files {
        if let Some(mime) = image_mime(path) {
            let bytes = STANDARD
                .decode(value)
                .map_err(|_| format!("{path}: Ungültiges Base64."))?;
            let signature = match mime {
                "image/png" => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
                "image/jpeg" => bytes.starts_with(&[0xff, 0xd8, 0xff]),
                "image/webp" => bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"),
                "image/gif" => bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a"),
                _ => false,
            };
            if !signature {
                return Err(format!("{path}: Inhalt passt nicht zum Bildformat."));
            }
            assets.insert(path.as_str(), format!("data:{mime};base64,{value}"));
        }
    }
    let fragment = Document::fragment(source.as_str());
    let mut html = String::new();
    let mut ids = HashSet::new();
    for child in fragment.html_root().children() {
        render(child, &assets, &mut ids, &mut html, 0)?;
    }
    if html.trim().is_empty() {
        return Err("index.html enthält keine sichtbare Übung.".into());
    }
    let css = check_css(files.get("style.css").map_or("", String::as_str), &assets)?;
    Ok(Package {
        html,
        css,
        script: script.clone(),
        progress_version: manifest.progress_version,
        imports,
        assets: assets
            .into_iter()
            .map(|(path, url)| (path.to_owned(), url))
            .collect(),
    })
}

fn render(
    node: NodeRef<'_>,
    assets: &BTreeMap<&str, String>,
    ids: &mut HashSet<String>,
    html: &mut String,
    depth: usize,
) -> Result<(), String> {
    if depth > 64 {
        return Err("HTML ist zu tief verschachtelt.".into());
    }
    if node.is_text() {
        html.push_str(&escape(&node.text()));
    }
    if !node.is_element() {
        return Ok(());
    }
    let name = node.node_name().ok_or("HTML-Element ohne Namen.")?;
    let tag = name.as_ref();
    if DENIED_TAGS.contains(&tag) {
        return Err(format!(
            "index.html: <{tag}> ist nicht erlaubt. Skripte gehören in exercise.js, Styles in style.css; Links und eingebettete Seiten gibt es nicht."
        ));
    }

    html.push('<');
    html.push_str(tag);
    for attr in node.attrs() {
        let key = attr.name.local.as_ref();
        let value = attr.value.as_ref();
        if key.starts_with("on") {
            return Err(format!(
                "index.html: {key} an <{tag}> ist nicht erlaubt; Ereignisse registriert exercise.js mit addEventListener."
            ));
        }
        if DENIED_ATTRIBUTES.contains(&key) {
            return Err(format!(
                "index.html: Attribut {key} an <{tag}> ist nicht erlaubt."
            ));
        }
        let value = match key {
            "href" | "src" => {
                if value.starts_with('#') {
                    value
                } else {
                    assets.get(value).map(String::as_str).ok_or_else(|| {
                        format!(
                            "index.html: {key}=\"{value}\" an <{tag}>: nur #id oder eine Bilddatei aus assets/ ist erlaubt."
                        )
                    })?
                }
            }
            "id" => {
                if value.starts_with("thia-") || value.is_empty() || !ids.insert(value.to_owned()) {
                    return Err(format!(
                        "index.html: ID fehlt oder ist doppelt vergeben: {value}"
                    ));
                }
                value
            }
            _ => value,
        };
        let name = match attr.name.prefix.as_deref() {
            Some(prefix) => format!("{prefix}:{key}"),
            None => key.to_owned(),
        };
        html.push(' ');
        html.push_str(&name);
        html.push_str("=\"");
        if html.len() + value.len() > MAX_PROJECT * 2 {
            return Err("Das eingebettete HTML darf bis zu 1 MiB enthalten.".into());
        }
        html.push_str(&escape(value));
        html.push('"');
    }
    html.push('>');
    if !VOID.contains(&tag) {
        for child in node.children() {
            render(child, assets, ids, html, depth + 1)?;
        }
        html.push_str(&format!("</{tag}>"));
    }
    Ok(())
}

/// Parses exercise.js as a module and returns the library specifiers it
/// imports. The frame's CSP is the boundary; these checks name problems
/// clearly instead of leaving the agent with silently blocked requests.
fn check_script(script: &str) -> Result<Vec<String>, String> {
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, script, SourceType::mjs()).parse();
    if let Some(error) = parsed.errors.first() {
        return Err(format!("exercise.js: {error}"));
    }
    let mut imports = Vec::new();
    for specifier in parsed.module_record.requested_modules.keys() {
        if !crate::libs::allowed(specifier) {
            let allowed: Vec<_> = crate::libs::IMPORTS.iter().map(|(name, _)| *name).collect();
            return Err(format!(
                "exercise.js: import „{specifier}“ ist nicht verfügbar. Erlaubt: {}.",
                allowed.join(", ")
            ));
        }
        imports.push(specifier.to_string());
    }
    imports.sort();
    let semantic = SemanticBuilder::new().build(&parsed.program).semantic;
    let mut globals: Vec<_> = semantic
        .scoping()
        .root_unresolved_references()
        .keys()
        .filter(|name| DENIED_GLOBALS.contains(name))
        .map(|name| name.to_string())
        .collect();
    let mut check = ScriptCheck::default();
    check.visit_program(&parsed.program);
    globals.extend(check.globals);
    globals.sort();
    globals.dedup();
    if let Some(name) = globals.first() {
        return Err(format!(
            "exercise.js: {name} ist nicht erlaubt. Übungen laufen ohne Netzwerk, Navigation und neue Fenster."
        ));
    }
    if check.dynamic_import {
        return Err(
            "exercise.js: import() ist nicht erlaubt; importiere Bibliotheken oben in der Datei."
                .into(),
        );
    }
    if let Some(url) = check.url {
        return Err(format!(
            "exercise.js: Die Adresse „{url}“ ist nicht erreichbar. Übungen laufen ohne Netzwerk; Bilder gehören nach assets/."
        ));
    }
    Ok(imports)
}

#[derive(Default)]
struct ScriptCheck {
    globals: Vec<String>,
    dynamic_import: bool,
    url: Option<String>,
}

impl ScriptCheck {
    fn member(&mut self, object: &Expression, property: &str) {
        if let Expression::Identifier(object) = object
            && GLOBAL_OBJECTS.contains(&object.name.as_str())
            && (DENIED_GLOBALS.contains(&property) || property == "sendBeacon")
        {
            self.globals.push(format!("{}.{property}", object.name));
        }
    }

    fn text(&mut self, text: &str) {
        for start in text.match_indices("http").map(|(i, _)| i) {
            let rest = &text[start..];
            if (rest.starts_with("http://") || rest.starts_with("https://"))
                && !rest.starts_with("http://www.w3.org/")
                && self.url.is_none()
            {
                let end = rest.find(|c: char| c.is_whitespace() || "\"'`)".contains(c));
                self.url = Some(rest[..end.unwrap_or(rest.len())].chars().take(80).collect());
            }
        }
    }
}

impl<'a> Visit<'a> for ScriptCheck {
    fn visit_static_member_expression(&mut self, it: &StaticMemberExpression<'a>) {
        self.member(&it.object, it.property.name.as_str());
        walk::walk_static_member_expression(self, it);
    }

    fn visit_computed_member_expression(&mut self, it: &ComputedMemberExpression<'a>) {
        if let Expression::StringLiteral(property) = &it.expression {
            self.member(&it.object, property.value.as_str());
        }
        walk::walk_computed_member_expression(self, it);
    }

    fn visit_import_expression(&mut self, it: &ImportExpression<'a>) {
        self.dynamic_import = true;
        walk::walk_import_expression(self, it);
    }

    fn visit_string_literal(&mut self, it: &StringLiteral<'a>) {
        self.text(it.value.as_str());
    }

    fn visit_template_element(&mut self, it: &TemplateElement<'a>) {
        self.text(it.value.raw.as_str());
    }
}

/// Rejects @import and url() that point anywhere but an asset, a fragment or
/// a data URL, and inlines asset references.
fn check_css(css: &str, assets: &BTreeMap<&str, String>) -> Result<String, String> {
    if css.to_ascii_lowercase().contains("@import") {
        return Err("style.css: @import ist nicht erlaubt.".into());
    }
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(start) = rest.to_ascii_lowercase().find("url(") {
        out.push_str(&rest[..start + 4]);
        rest = &rest[start + 4..];
        let end = rest
            .find(')')
            .ok_or("style.css: url( ohne schließende Klammer.")?;
        let target = rest[..end].trim().trim_matches(|c| c == '"' || c == '\'');
        if let Some(url) = assets.get(target) {
            out.push('"');
            out.push_str(url);
            out.push('"');
        } else if target.starts_with('#') || target.starts_with("data:") {
            out.push_str(&rest[..end]);
        } else {
            return Err(format!(
                "style.css: url({target}) ist nicht erreichbar; nur Bilder aus assets/ sind erlaubt."
            ));
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    Ok(out)
}
