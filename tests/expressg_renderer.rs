//! The EXPRESS-G renderer bridge (expressir#1092): document validation,
//! engine discovery and the typed errors matching
//! `Expressir::Interop::Expressg::Renderer` (`InvalidDocument`,
//! `Unavailable`, `Unsupported`, `Render`).

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use expressir::interop::expressg::{render_svg, RenderErrorKind};

fn document() -> String {
    serde_json::json!({
        "dim": "0.2",
        "notation": "express-g",
        "title": "Demo diagram",
        "description": "EXPRESS-G demo diagram",
        "graph": {
            "id": "demo",
            "layoutOptions": {"elk.algorithm": "layered"},
            "children": [
                {"id": "entity-a", "width": 100, "height": 40, "shape": "rect",
                 "content": [{"kind": "label", "text": "a", "role": "title"}]},
                {"id": "entity-b", "width": 100, "height": 40, "shape": "rect",
                 "content": [{"kind": "label", "text": "b", "role": "title"}]}
            ],
            "edges": [
                {"id": "subtype-b", "sources": ["entity-b"], "targets": ["entity-a"],
                 "style": "generalization", "line": "thick",
                 "ends": {"target": "open-circle"}, "labels": []}
            ]
        }
    })
    .to_string()
}

fn temp_dir(tag: &str) -> PathBuf {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "expressir-expressg-{tag}-{}-{nanos}-{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("temp dir");
    dir
}

struct Cleanup(PathBuf);

impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(unix)]
fn write_script(dir: &std::path::Path, name: &str, body: &str) -> String {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(name);
    fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("write script");
    let mut permissions = fs::metadata(&path).expect("metadata").permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&path, permissions).expect("chmod");
    path.to_string_lossy().into_owned()
}

/// Builds the renderer options JSON with serde_json so platform paths
/// (Windows backslashes) are escaped correctly on every host.
fn env_options(env: serde_json::Value) -> String {
    serde_json::json!({ "env": env }).to_string()
}

#[test]
fn invalid_documents_match_the_ruby_messages() {
    let error = render_svg("{", None).unwrap_err();
    assert_eq!(error.kind, RenderErrorKind::InvalidDocument);
    assert!(
        error
            .message
            .starts_with("DIM document is not valid JSON: "),
        "{}",
        error.message
    );

    let error = render_svg("[]", None).unwrap_err();
    assert_eq!(error.kind, RenderErrorKind::InvalidDocument);
    assert_eq!(
        error.message,
        "DIM document must be a JSON object, got Array"
    );

    let mut legacy: serde_json::Value = serde_json::from_str(&document()).unwrap();
    legacy["dim"] = serde_json::json!("0.1");
    let error = render_svg(&legacy.to_string(), None).unwrap_err();
    assert_eq!(error.kind, RenderErrorKind::InvalidDocument);
    assert_eq!(
        error.message,
        "the EXPRESS-G renderer renders DIM 0.2 documents only; got DIM \"0.1\" \
         (emit the document with Expressir::Interop::Expressg)"
    );

    // A missing `dim` renders as the ruby `nil` inspect.
    let mut missing = serde_json::from_str::<serde_json::Value>(&document()).unwrap();
    missing.as_object_mut().unwrap().remove("dim");
    let error = render_svg(&missing.to_string(), None).unwrap_err();
    assert_eq!(error.kind, RenderErrorKind::InvalidDocument);
    assert!(error.message.contains("got DIM nil"), "{}", error.message);

    // Validation precedes engine discovery.
    let error = render_svg(
        "{}",
        Some(&env_options(serde_json::json!({
            "EXPRESSIR_ETASSIA_BIN": "/nonexistent/etassia"
        }))),
    )
    .unwrap_err();
    assert_eq!(error.kind, RenderErrorKind::InvalidDocument);
    assert!(error.message.contains("got DIM nil"), "{}", error.message);
}

#[test]
fn missing_and_unavailable_engines_are_typed() {
    let error = render_svg(
        &document(),
        Some(&env_options(serde_json::json!({
            "EXPRESSIR_ETASSIA_BIN": "/nonexistent/etassia"
        }))),
    )
    .unwrap_err();
    assert_eq!(error.kind, RenderErrorKind::Unavailable);
    assert_eq!(
        error.message,
        "etassia executable not found at /nonexistent/etassia (EXPRESSIR_ETASSIA_BIN)"
    );

    let cleanup = Cleanup(temp_dir("empty"));
    let path = cleanup.0.to_string_lossy().into_owned();
    let error = render_svg(
        &document(),
        Some(&env_options(serde_json::json!({"PATH": path}))),
    )
    .unwrap_err();
    assert_eq!(error.kind, RenderErrorKind::Unavailable);
    assert!(
        error.message.starts_with("etassia is not available: "),
        "{}",
        error.message
    );
    assert!(
        error.message.contains("EXPRESSIR_ETASSIA_BIN"),
        "{}",
        error.message
    );

    // Windows-style paths carry backslashes: the options JSON must encode
    // them so the lookup reaches the engine instead of failing to parse.
    let error = render_svg(
        &document(),
        Some(&env_options(serde_json::json!({
            "EXPRESSIR_ETASSIA_BIN": r"C:\nonexistent\etassia.exe"
        }))),
    )
    .unwrap_err();
    assert_eq!(error.kind, RenderErrorKind::Unavailable);
    assert_eq!(
        error.message,
        r"etassia executable not found at C:\nonexistent\etassia.exe (EXPRESSIR_ETASSIA_BIN)"
    );
    let error = render_svg(
        &document(),
        Some(&env_options(serde_json::json!({
            "PATH": r"C:\nonexistent\etassia-bin"
        }))),
    )
    .unwrap_err();
    assert_eq!(error.kind, RenderErrorKind::Unavailable);
    assert!(
        error.message.starts_with("etassia is not available: "),
        "{}",
        error.message
    );
}

#[test]
fn bad_render_options_are_reported() {
    let error = render_svg(&document(), Some(r#"{"env": 5}"#)).unwrap_err();
    assert_eq!(error.kind, RenderErrorKind::Render);
    assert_eq!(error.message, "options json: env must be an object or null");

    let error = render_svg(&document(), Some(r#"{"env": {"A": 5}}"#)).unwrap_err();
    assert_eq!(error.kind, RenderErrorKind::Render);
    assert_eq!(
        error.message,
        "options json: env[A] must be a string or null"
    );

    let error = render_svg(&document(), Some("{not json")).unwrap_err();
    assert_eq!(error.kind, RenderErrorKind::Render);
    assert!(
        error.message.starts_with("options json:"),
        "{}",
        error.message
    );
}

#[cfg(unix)]
#[test]
fn failing_engines_classify_as_render_errors() {
    if !std::path::Path::new("/usr/bin/false").is_file() {
        return;
    }
    let error = render_svg(
        &document(),
        Some(&env_options(serde_json::json!({
            "EXPRESSIR_ETASSIA_BIN": "/usr/bin/false"
        }))),
    )
    .unwrap_err();
    assert_eq!(error.kind, RenderErrorKind::Render);
    assert!(
        error.message.starts_with("etassia render failed (exit 1)"),
        "{}",
        error.message
    );

    let dir = temp_dir("fail");
    let _cleanup = Cleanup(dir.clone());
    let script = write_script(&dir, "etassia", "echo boom >&2\nexit 2");
    let error = render_svg(
        &document(),
        Some(&env_options(
            serde_json::json!({"EXPRESSIR_ETASSIA_BIN": script}),
        )),
    )
    .unwrap_err();
    assert_eq!(error.kind, RenderErrorKind::Render);
    assert_eq!(error.message, "etassia render failed (exit 2): boom");
}

#[cfg(unix)]
#[test]
fn engines_predating_dim_02_classify_as_unsupported() {
    let dir = temp_dir("unsupported");
    let _cleanup = Cleanup(dir.clone());
    let script = write_script(
        &dir,
        "etassia",
        "printf '%s\\n' 'unknown field `title`' >&2\nexit 1",
    );
    let error = render_svg(
        &document(),
        Some(&env_options(
            serde_json::json!({"EXPRESSIR_ETASSIA_BIN": script}),
        )),
    )
    .unwrap_err();
    assert_eq!(error.kind, RenderErrorKind::Unsupported);
    assert!(
        error
            .message
            .starts_with("etassia cannot render DIM 0.2: unknown field `title`"),
        "{}",
        error.message
    );
    assert!(
        error.message.contains("etassia/etassia#597"),
        "{}",
        error.message
    );

    let script = write_script(&dir, "variant", "echo 'unknown variant 0.2' >&2\nexit 1");
    let error = render_svg(
        &document(),
        Some(&env_options(
            serde_json::json!({"EXPRESSIR_ETASSIA_BIN": script}),
        )),
    )
    .unwrap_err();
    assert_eq!(error.kind, RenderErrorKind::Unsupported);
    assert!(
        error.message.contains("unknown variant 0.2"),
        "{}",
        error.message
    );

    // An unknown field outside the DIM 0.2 vocabulary is a plain render
    // failure, not an unsupported engine.
    let script = write_script(&dir, "other", "echo 'unknown field `bogus`' >&2\nexit 1");
    let error = render_svg(
        &document(),
        Some(&env_options(
            serde_json::json!({"EXPRESSIR_ETASSIA_BIN": script}),
        )),
    )
    .unwrap_err();
    assert_eq!(error.kind, RenderErrorKind::Render);
}

#[cfg(unix)]
#[test]
fn a_working_engine_renders_svg_through_both_discovery_paths() {
    let dir = temp_dir("render");
    let _cleanup = Cleanup(dir.clone());
    let script = write_script(
        &dir,
        "etassia",
        "printf '%s' '<svg xmlns=\"http://www.w3.org/2000/svg\">Demo diagram</svg>' > \"$4\"",
    );

    let explicit = env_options(serde_json::json!({"EXPRESSIR_ETASSIA_BIN": script}));
    let svg = render_svg(&document(), Some(&explicit)).expect("render");
    assert!(svg.starts_with("<svg"), "{svg}");
    assert!(svg.contains("Demo diagram"), "{svg}");
    assert_eq!(render_svg(&document(), Some(&explicit)).unwrap(), svg);

    // PATH discovery: the executable is found on the hash's PATH.
    let path = format!(
        "{}:{}",
        dir.to_string_lossy(),
        std::env::var("PATH").unwrap_or_default()
    );
    let svg_path = render_svg(
        &document(),
        Some(&env_options(serde_json::json!({"PATH": path}))),
    )
    .expect("render via PATH");
    assert_eq!(svg_path, svg);

    // An explicit BIN wins over a failing executable on PATH.
    let failing = temp_dir("failing-path");
    let _failing_cleanup = Cleanup(failing.clone());
    write_script(&failing, "etassia", "exit 3");
    let path = format!(
        "{}:{}",
        failing.to_string_lossy(),
        std::env::var("PATH").unwrap_or_default()
    );
    let svg_priority = render_svg(
        &document(),
        Some(&env_options(serde_json::json!({
            "PATH": path,
            "EXPRESSIR_ETASSIA_BIN": script
        }))),
    )
    .expect("explicit executable wins");
    assert_eq!(svg_priority, svg);
}

#[cfg(unix)]
#[test]
fn renderer_environment_overrides_are_passed_to_the_engine() {
    let dir = temp_dir("env");
    let _cleanup = Cleanup(dir.clone());
    let script = write_script(
        &dir,
        "etassia",
        "printf '%s%s%s' '<svg>' \"$EXPRESSIR_TEST_VAR\" '</svg>' > \"$4\"",
    );
    let svg = render_svg(
        &document(),
        Some(&env_options(serde_json::json!({
            "EXPRESSIR_ETASSIA_BIN": script,
            "EXPRESSIR_TEST_VAR": "hello"
        }))),
    )
    .expect("render with env");
    assert_eq!(svg, "<svg>hello</svg>");
}

#[cfg(unix)]
#[test]
fn engine_output_is_sanity_checked() {
    let dir = temp_dir("output");
    let _cleanup = Cleanup(dir.clone());
    let missing = write_script(&dir, "no-output", "exit 0");
    let error = render_svg(
        &document(),
        Some(&env_options(
            serde_json::json!({"EXPRESSIR_ETASSIA_BIN": missing}),
        )),
    )
    .unwrap_err();
    assert_eq!(error.kind, RenderErrorKind::Render);
    assert_eq!(error.message, "etassia did not write an SVG");

    let not_svg = write_script(&dir, "not-svg", "printf 'not svg' > \"$4\"");
    let error = render_svg(
        &document(),
        Some(&env_options(
            serde_json::json!({"EXPRESSIR_ETASSIA_BIN": not_svg}),
        )),
    )
    .unwrap_err();
    assert_eq!(error.kind, RenderErrorKind::Render);
    assert_eq!(error.message, "etassia did not return an SVG document");

    let empty = write_script(&dir, "empty", ": > \"$4\"");
    let error = render_svg(
        &document(),
        Some(&env_options(
            serde_json::json!({"EXPRESSIR_ETASSIA_BIN": empty}),
        )),
    )
    .unwrap_err();
    assert_eq!(error.kind, RenderErrorKind::Render);
    assert_eq!(error.message, "etassia rendered no SVG output");
}
