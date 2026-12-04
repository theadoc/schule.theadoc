//! Bundles the workshop frontend (Preact + TypeScript in web/workshop) and the
//! libraries exercises may import (three.js, d3, KaTeX) with esbuild from
//! node_modules into OUT_DIR. src/workshop.rs embeds the workshop bundle;
//! src/libs.rs embeds the libraries through the generated `libs.rs`.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

fn esbuild(args: &[&str], out: &Path, minify: bool) {
    let mut command = Command::new("node_modules/.bin/esbuild");
    command.args(args).args([
        "--bundle",
        "--target=es2022",
        "--log-level=warning",
        "--legal-comments=none",
    ]);
    command.arg(format!("--outfile={}", out.display()));
    if minify {
        command.arg("--minify");
    }
    let status = command
        .status()
        .expect("esbuild konnte nicht gestartet werden");
    assert!(status.success(), "esbuild ist fehlgeschlagen");
}

/// The exact version installed from package-lock.json.
fn version(package: &str) -> String {
    let manifest = fs::read_to_string(format!("node_modules/{package}/package.json"))
        .unwrap_or_else(|_| panic!("node_modules/{package} fehlt; führe `npm ci` aus."));
    let start = manifest.find("\"version\"").expect("version fehlt") + 9;
    let rest = &manifest[start..];
    let rest = &rest[rest.find('"').unwrap() + 1..];
    rest[..rest.find('"').unwrap()].to_owned()
}

struct Library {
    /// Served path below /lib/.
    path: String,
    content_type: &'static str,
    file: PathBuf,
}

fn main() {
    println!("cargo:rerun-if-changed=web/workshop");
    println!("cargo:rerun-if-changed=vendor/theadoc-brand");
    println!("cargo:rerun-if-changed=package-lock.json");
    if !Path::new("node_modules/.bin/esbuild").exists() {
        panic!(
            "node_modules/.bin/esbuild fehlt. Führe `npm ci` aus, um die Werkstatt zu bauen \
             (run `npm ci` to install the frontend build tools)."
        );
    }
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let release = env::var("PROFILE").as_deref() == Ok("release");
    esbuild(
        &[
            "web/workshop/main.tsx",
            "--format=iife",
            "--jsx=automatic",
            "--jsx-import-source=preact",
            "--loader:.svg=text",
        ],
        &out.join("workshop.js"),
        release,
    );

    // Each import specifier an exercise may use, and the module it maps to.
    let three = format!("three@{}", version("three"));
    let d3 = format!("d3@{}", version("d3"));
    let katex = format!("katex@{}", version("katex"));
    let modules = [
        (
            "three",
            format!("{three}/three.js"),
            "node_modules/three/build/three.module.js",
            vec![],
        ),
        (
            "three/addons/controls/OrbitControls.js",
            format!("{three}/OrbitControls.js"),
            "node_modules/three/examples/jsm/controls/OrbitControls.js",
            vec!["--external:three"],
        ),
        (
            "d3",
            format!("{d3}/d3.js"),
            "node_modules/d3/src/index.js",
            vec![],
        ),
        (
            "katex",
            format!("{katex}/katex.js"),
            "node_modules/katex/dist/katex.mjs",
            vec![],
        ),
    ];
    let mut libraries = Vec::new();
    let mut imports = String::new();
    for (specifier, path, entry, extra) in &modules {
        let file = out.join("lib").join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        let mut args = vec![*entry, "--format=esm"];
        args.extend(extra.iter().copied());
        esbuild(&args, &file, true);
        imports.push_str(&format!("    ({specifier:?}, {path:?}),\n"));
        libraries.push(Library {
            path: path.clone(),
            content_type: "text/javascript; charset=utf-8",
            file,
        });
    }
    // KaTeX's stylesheet loads its fonts relative to itself; browsers take woff2.
    let dist = Path::new("node_modules/katex/dist");
    libraries.push(Library {
        path: format!("{katex}/katex.min.css"),
        content_type: "text/css; charset=utf-8",
        file: fs::canonicalize(dist.join("katex.min.css")).unwrap(),
    });
    let mut fonts: Vec<_> = fs::read_dir(dist.join("fonts"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == "woff2"))
        .collect();
    fonts.sort();
    for font in fonts {
        libraries.push(Library {
            path: format!(
                "{katex}/fonts/{}",
                font.file_name().unwrap().to_str().unwrap()
            ),
            content_type: "font/woff2",
            file: fs::canonicalize(font).unwrap(),
        });
    }

    let mut table = String::from(
        "/// Served files below /lib/: (path, content type, bytes).\npub const FILES: &[(&str, &str, &[u8])] = &[\n",
    );
    for library in &libraries {
        table.push_str(&format!(
            "    ({:?}, {:?}, include_bytes!({:?})),\n",
            library.path,
            library.content_type,
            library.file.display().to_string()
        ));
    }
    table.push_str("];\n\n/// Import specifiers exercises may use, and the file each maps to.\npub const IMPORTS: &[(&str, &str)] = &[\n");
    table.push_str(&imports);
    table.push_str(&format!(
        "];\n\n/// Stylesheet a frame links when the exercise imports KaTeX.\npub const KATEX_CSS: &str = {:?};\n",
        format!("{katex}/katex.min.css")
    ));
    fs::write(out.join("libs.rs"), table).unwrap();
}
