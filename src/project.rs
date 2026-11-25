use std::collections::{BTreeMap, HashSet};

use base64::{Engine, engine::general_purpose::STANDARD};
use dom_query::{Document, NodeRef};
use oxc_allocator::Allocator;
use oxc_parser::Parser;
use oxc_span::SourceType;
use serde::{Deserialize, Serialize};

use crate::db::Files;

pub const CONTRACT: &str = include_str!("../web/contract.md");

const MAX_PROJECT: usize = 512 * 1024;
const MAX_FILES: usize = 32;
const TAGS: &[&str] = &[
    "article",
    "aside",
    "main",
    "section",
    "header",
    "footer",
    "div",
    "span",
    "h1",
    "h2",
    "h3",
    "h4",
    "p",
    "strong",
    "em",
    "b",
    "i",
    "small",
    "br",
    "hr",
    "code",
    "pre",
    "blockquote",
    "ul",
    "ol",
    "li",
    "dl",
    "dt",
    "dd",
    "figure",
    "figcaption",
    "img",
    "form",
    "label",
    "input",
    "button",
    "select",
    "option",
    "textarea",
    "fieldset",
    "legend",
    "output",
    "details",
    "summary",
    "table",
    "caption",
    "thead",
    "tbody",
    "tfoot",
    "tr",
    "td",
    "th",
];
const VOID: &[&str] = &["br", "hr", "img", "input"];
const ATTRIBUTES: &[&str] = &[
    "id",
    "class",
    "title",
    "lang",
    "dir",
    "role",
    "hidden",
    "for",
    "name",
    "value",
    "disabled",
    "checked",
    "required",
    "readonly",
    "placeholder",
    "autocomplete",
    "inputmode",
    "min",
    "max",
    "step",
    "maxlength",
    "selected",
    "open",
    "rows",
    "cols",
    "colspan",
    "rowspan",
    "scope",
    "alt",
    "width",
    "height",
];
const INPUT_TYPES: &[&str] = &[
    "text", "number", "checkbox", "radio", "range", "button", "submit", "reset",
];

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

    let allocator = Allocator::default();
    let wrapped = format!("\"use strict\";\nfunction runExercise(thia) {{\n{script}\n}}");
    let parsed = Parser::new(&allocator, &wrapped, SourceType::cjs()).parse();
    if let Some(error) = parsed.errors.first() {
        return Err(format!("exercise.js: {error}"));
    }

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
    Ok(Package {
        html,
        css: files.get("style.css").cloned().unwrap_or_default(),
        script: script.clone(),
        progress_version: manifest.progress_version,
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
    if !TAGS.contains(&tag) {
        return Err(format!("index.html: <{tag}> ist nicht erlaubt."));
    }

    html.push('<');
    html.push_str(tag);
    for attr in node.attrs() {
        let key = attr.name.local.as_ref();
        let value = attr.value.as_ref();
        let value = match key {
            "src" if tag == "img" => assets
                .get(value)
                .ok_or_else(|| format!("Bilddatei fehlt: {value}"))?
                .as_str(),
            "type" if tag == "input" && INPUT_TYPES.contains(&value) => value,
            "type" if tag == "button" && ["button", "submit", "reset"].contains(&value) => value,
            "id" => {
                if value.starts_with("thia-") || value.is_empty() || !ids.insert(value.to_owned()) {
                    return Err(format!(
                        "index.html: ID fehlt oder ist doppelt vergeben: {value}"
                    ));
                }
                value
            }
            _ if ATTRIBUTES.contains(&key)
                || key.starts_with("aria-")
                || key.starts_with("data-") =>
            {
                value
            }
            _ => {
                return Err(format!(
                    "index.html: Attribut {key} an <{tag}> ist nicht erlaubt."
                ));
            }
        };
        html.push(' ');
        html.push_str(key);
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
