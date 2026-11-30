//! Bundles the workshop frontend (Preact + TypeScript in web/workshop) with
//! esbuild from node_modules into OUT_DIR, where src/workshop.rs embeds it.

use std::{env, path::Path, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=web/workshop");
    println!("cargo:rerun-if-changed=package-lock.json");
    let esbuild = Path::new("node_modules/.bin/esbuild");
    if !esbuild.exists() {
        panic!(
            "node_modules/.bin/esbuild fehlt. Führe `npm ci` aus, um die Werkstatt zu bauen \
             (run `npm ci` to install the frontend build tools)."
        );
    }
    let out = Path::new(&env::var("OUT_DIR").unwrap()).join("workshop.js");
    let mut command = Command::new(esbuild);
    command.args([
        "web/workshop/main.tsx",
        "--bundle",
        "--format=iife",
        "--target=es2022",
        "--jsx=automatic",
        "--jsx-import-source=preact",
        "--log-level=warning",
        "--legal-comments=none",
    ]);
    command.arg(format!("--outfile={}", out.display()));
    if env::var("PROFILE").as_deref() == Ok("release") {
        command.arg("--minify");
    }
    let status = command
        .status()
        .expect("esbuild konnte nicht gestartet werden");
    assert!(status.success(), "esbuild ist fehlgeschlagen");
}
