//! Pinned libraries exercises may import: three.js, d3 and KaTeX. build.rs
//! bundles them from node_modules; the exercise host serves them below /lib/,
//! and the frame maps the import specifiers to them with an import map.

use axum::{
    extract::Path,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use serde_json::{Map, Value, json};

include!(concat!(env!("OUT_DIR"), "/libs.rs"));

/// A served file below /lib/: (content type, bytes).
pub fn file(path: &str) -> Option<(&'static str, &'static [u8])> {
    FILES
        .iter()
        .find(|(name, _, _)| *name == path)
        .map(|(_, kind, bytes)| (*kind, *bytes))
}

pub fn allowed(specifier: &str) -> bool {
    IMPORTS.iter().any(|(name, _)| *name == specifier)
}

/// The import map for a frame whose libraries live at `{base}/lib/`.
pub fn import_map(base: &str) -> String {
    let imports: Map<String, Value> = IMPORTS
        .iter()
        .map(|(name, path)| ((*name).to_owned(), json!(format!("{base}/lib/{path}"))))
        .collect();
    json!({ "imports": imports }).to_string()
}

pub async fn serve(Path(path): Path<String>) -> Response {
    match file(&path) {
        Some((kind, bytes)) => (
            [
                (header::CONTENT_TYPE, kind),
                (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
                // Exercise frames have an opaque origin; modules and fonts load in CORS mode.
                (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
            ],
            bytes,
        )
            .into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}
