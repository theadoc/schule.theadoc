//! The theadoc schule logos and colours, vendored from theadoc-core/brand.

use axum::{Router, http::header, routing::get};

use crate::App;

/// The one-line wordmark for headers, stroked in currentColor.
pub const WORDMARK: &str = include_str!("../vendor/theadoc-brand/theadoc-schule.svg");
/// The two-line wordmark for the sign-in pages.
pub const STACKED: &str = include_str!("../vendor/theadoc-brand/theadoc-schule-stacked.svg");
/// Links to the favicons, for every page's head.
pub const ICONS: &str = r#"<link rel="icon" href="/favicon.svg" type="image/svg+xml"><link rel="apple-touch-icon" href="/apple-touch-icon.png">"#;

/// The favicons, served by the workshop and the lesson host alike.
pub fn routes() -> Router<App> {
    Router::new()
        .route(
            "/favicon.svg",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "image/svg+xml")],
                    include_str!("../vendor/theadoc-brand/favicon-schule.svg"),
                )
            }),
        )
        .route(
            "/apple-touch-icon.png",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "image/png")],
                    include_bytes!("../vendor/theadoc-brand/favicon-schule-180.png").as_slice(),
                )
            }),
        )
}
