//! The etassia DIM 0.2 renderer bridge — a port of the native half of
//! `Expressir::Interop::Expressg::Renderer` (expressir#1057, #1092).
//!
//! The ruby renderer discovers an etassia engine through an explicit
//! executable (`EXPRESSIR_ETASSIA_BIN`), the in-process `etassia` /
//! `etassia-native` gems, a child ruby bridge, and `etassia` on PATH.
//! The core bridge is language-neutral: it validates the document with
//! the same `InvalidDocumentError` messages, runs an external etassia
//! executable (`etassia render FILE --output OUT`) from
//! `EXPRESSIR_ETASSIA_BIN` or PATH, and classifies failures into the
//! same typed errors. The in-process gem paths stay Ruby-tier only; the
//! wasm surface has no process execution, so it exposes DIM emission
//! only and reports `Unavailable` from this bridge.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use super::dim::{inspect_value, DIM_VERSION};

const BIN_ENV: &str = "EXPRESSIR_ETASSIA_BIN";

/// The typed renderer error classes of `Expressg::Renderer`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderErrorKind {
    /// The document handed to the renderer is not a DIM 0.2 document.
    InvalidDocument,
    /// No etassia engine (gem, native wrapper or executable) exists.
    Unavailable,
    /// An etassia engine exists but cannot render DIM 0.2.
    Unsupported,
    /// The engine failed while rendering the document.
    Render,
}

impl RenderErrorKind {
    /// The stable snake_case spelling used by the C ABI's
    /// `expr_expressg_render_error_kind` and the bindings.
    pub fn as_str(self) -> &'static str {
        match self {
            RenderErrorKind::InvalidDocument => "invalid_document",
            RenderErrorKind::Unavailable => "unavailable",
            RenderErrorKind::Unsupported => "unsupported",
            RenderErrorKind::Render => "render",
        }
    }
}

/// A classified renderer failure: the kind plus the message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenderError {
    pub kind: RenderErrorKind,
    pub message: String,
}

impl RenderError {
    pub fn invalid_document(message: impl Into<String>) -> Self {
        RenderError {
            kind: RenderErrorKind::InvalidDocument,
            message: message.into(),
        }
    }

    pub fn unavailable(message: impl Into<String>) -> Self {
        RenderError {
            kind: RenderErrorKind::Unavailable,
            message: message.into(),
        }
    }

    pub fn unsupported(message: impl Into<String>) -> Self {
        RenderError {
            kind: RenderErrorKind::Unsupported,
            message: message.into(),
        }
    }

    pub fn render(message: impl Into<String>) -> Self {
        RenderError {
            kind: RenderErrorKind::Render,
            message: message.into(),
        }
    }

    pub fn kind(&self) -> RenderErrorKind {
        self.kind
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for RenderError {}

/// The environment overrides a renderer call runs with (the ruby
/// `Renderer.new(env:)` hash): when present, lookups read only this
/// map instead of the process environment.
pub(crate) struct RenderEnv {
    vars: BTreeMap<String, String>,
}

pub(crate) fn env_from_options(
    options: Option<&Map<String, Value>>,
) -> Result<Option<RenderEnv>, String> {
    let Some(map) = options else {
        return Ok(None);
    };
    match map.get("env") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Object(vars)) => {
            let mut env = BTreeMap::new();
            for (key, value) in vars {
                match value {
                    Value::String(text) => {
                        env.insert(key.clone(), text.clone());
                    }
                    Value::Null => {}
                    _ => return Err(format!("options json: env[{key}] must be a string or null")),
                }
            }
            Ok(Some(RenderEnv { vars: env }))
        }
        Some(_) => Err("options json: env must be an object or null".to_string()),
    }
}

/// Ruby `Hash#inspect` class names for the JSON value classes.
fn ruby_class(value: &Value) -> &'static str {
    match value {
        Value::Null => "NilClass",
        Value::Bool(true) => "TrueClass",
        Value::Bool(false) => "FalseClass",
        Value::Number(number) => {
            if number.is_i64() || number.is_u64() {
                "Integer"
            } else {
                "Float"
            }
        }
        Value::String(_) => "String",
        Value::Array(_) => "Array",
        Value::Object(_) => "Hash",
    }
}

fn env_value(env: Option<&RenderEnv>, name: &str) -> Option<String> {
    let value = match env {
        Some(env) => env.vars.get(name).cloned(),
        None => std::env::var(name).ok(),
    };
    value.filter(|value| !value.is_empty())
}

fn path_from_env(env: Option<&RenderEnv>) -> Option<String> {
    if let Some(env) = env {
        if let Some(path) = env.vars.get("PATH") {
            return Some(path.clone());
        }
    }
    std::env::var("PATH").ok()
}

const DIM_02_FIELDS: &[&str] = &[
    "title",
    "description",
    "shape",
    "stroke",
    "bars",
    "frame",
    "divider",
    "line",
    "ends",
    "labels",
    "link",
    "placement",
    "side",
    "offset",
    "children",
    "ports",
    "sections",
];

const UNSUPPORTED_PATTERN: &[&str] = &[
    "DIM version",
    "not supported",
    "speaks",
    "DIM renderer",
    "etassia-native",
    "no DIM",
    "unknown variant",
];

fn unsupported_message(message: &str) -> bool {
    if UNSUPPORTED_PATTERN
        .iter()
        .any(|pattern| message.contains(pattern))
    {
        return true;
    }
    let needle = "unknown field ";
    let mut rest = message;
    while let Some(position) = rest.find(needle) {
        let after = &rest[position + needle.len()..];
        if let Some(open) = after.chars().next() {
            if open == '`' || open == '\'' || open == '"' {
                let field: String = after
                    .chars()
                    .skip(1)
                    .take_while(|ch| *ch != '`' && *ch != '\'' && *ch != '"')
                    .collect();
                if !field.is_empty() && DIM_02_FIELDS.contains(&field.as_str()) {
                    return true;
                }
            }
        }
        rest = after;
    }
    false
}

fn unsupported_error(detail: &str) -> RenderError {
    RenderError::unsupported(format!(
        "etassia cannot render DIM 0.2: {detail}. DIM 0.2 rendering requires an etassia \
         release carrying etassia/etassia#597 and etassia/etassia-rs#117 (the etassia-native \
         engine with DIM 0.2 support)"
    ))
}

fn with_detail(base: &str, detail: &str) -> String {
    if detail.is_empty() {
        base.to_string()
    } else {
        format!("{base}: {detail}")
    }
}

fn unavailable_message() -> String {
    format!(
        "etassia is not available: install the etassia executable and put it on PATH, \
         or set {BIN_ENV} to an etassia executable"
    )
}

/// `ensure_svg`: the engine must have produced a non-empty document
/// starting with `<` (after leading whitespace).
fn ensure_svg(svg: &str, engine: &str) -> Result<String, RenderError> {
    if svg.is_empty() {
        return Err(RenderError::render(format!(
            "{engine} rendered no SVG output"
        )));
    }
    if !svg.trim_start().starts_with('<') {
        return Err(RenderError::render(format!(
            "{engine} did not return an SVG document"
        )));
    }
    Ok(svg.to_string())
}

/// Parses both sides of the CLI output detail (`stderr`, then `stdout`,
/// trimmed and joined by a space).
fn cli_detail(stdout: &str, stderr: &str) -> String {
    [stderr.trim(), stdout.trim()]
        .into_iter()
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Renders a DIM 0.2 document (JSON text) to SVG through an etassia
/// executable.
pub(crate) fn render(document_json: &str, env: Option<&RenderEnv>) -> Result<String, RenderError> {
    // ---- document validation ----
    let parsed: Value = serde_json::from_str(document_json).map_err(|err| {
        RenderError::invalid_document(format!("DIM document is not valid JSON: {err}"))
    })?;
    let Some(object) = parsed.as_object() else {
        return Err(RenderError::invalid_document(format!(
            "DIM document must be a JSON object, got {}",
            ruby_class(&parsed)
        )));
    };
    let version = match object.get("dim") {
        None | Some(Value::Null) => Value::Null,
        Some(value) => value.clone(),
    };
    if version != Value::String(DIM_VERSION.to_string()) {
        return Err(RenderError::invalid_document(format!(
            "the EXPRESS-G renderer renders DIM {DIM_VERSION} documents only; got DIM {} \
             (emit the document with Expressir::Interop::Expressg)",
            inspect_value(&version)
        )));
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        native::render(document_json, env)
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = env;
        Err(RenderError::unavailable(
            "etassia SVG rendering is not available on the wasm surface: emit the DIM 0.2 \
             document and render it with the etassia engine",
        ))
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::ffi::OsStr;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::{
        cli_detail, ensure_svg, env_value, path_from_env, unavailable_message, unsupported_error,
        unsupported_message, with_detail, RenderEnv, RenderError, BIN_ENV,
    };

    fn is_executable_file(path: &Path) -> bool {
        if !path.is_file() {
            return false;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            path.metadata()
                .map(|metadata| metadata.permissions().mode() & 0o111 != 0)
                .unwrap_or(false)
        }
        #[cfg(not(unix))]
        {
            true
        }
    }

    fn cli_executable(env: Option<&RenderEnv>) -> Option<String> {
        let path = path_from_env(env)?;
        let separator = if cfg!(windows) { ';' } else { ':' };
        for dir in path.split(separator) {
            if dir.is_empty() {
                continue;
            }
            let candidate = Path::new(dir).join("etassia");
            if is_executable_file(&candidate) {
                return Some(candidate.to_string_lossy().into_owned());
            }
        }
        None
    }

    fn temp_directory() -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "expressir-expressg-{}-{nanos}-{sequence}",
            std::process::id()
        ))
    }

    struct Cleanup(PathBuf);

    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn render_via_cli(
        json: &str,
        executable: &str,
        env: Option<&RenderEnv>,
    ) -> Result<String, RenderError> {
        let dir = temp_directory();
        std::fs::create_dir_all(&dir).map_err(|err| {
            RenderError::render(format!("etassia failed to render DIM 0.2: {err}"))
        })?;
        let _cleanup = Cleanup(dir.clone());
        let input = dir.join("diagram.dim");
        let output = dir.join("diagram.svg");
        std::fs::write(&input, json.as_bytes()).map_err(|err| {
            RenderError::render(format!("etassia failed to render DIM 0.2: {err}"))
        })?;
        let mut command = Command::new(OsStr::new(executable));
        command
            .arg("render")
            .arg(&input)
            .arg("--output")
            .arg(&output);
        if let Some(env) = env {
            for (key, value) in &env.vars {
                command.env(key, value);
            }
        }
        let result = command.output().map_err(|err| {
            RenderError::render(format!("etassia failed to render DIM 0.2: {err}"))
        })?;
        let stdout = String::from_utf8_lossy(&result.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&result.stderr).into_owned();
        if !result.status.success() {
            let detail = cli_detail(&stdout, &stderr);
            if unsupported_message(&detail) {
                return Err(unsupported_error(&detail));
            }
            let code = result
                .status
                .code()
                .map(|code| code.to_string())
                .unwrap_or_default();
            return Err(RenderError::render(with_detail(
                &format!("etassia render failed (exit {code})"),
                &detail,
            )));
        }
        if !output.is_file() {
            let detail = cli_detail(&stdout, &stderr);
            return Err(RenderError::render(with_detail(
                "etassia did not write an SVG",
                &detail,
            )));
        }
        let bytes = std::fs::read(&output).map_err(|err| {
            RenderError::render(format!("etassia failed to render DIM 0.2: {err}"))
        })?;
        let svg = String::from_utf8_lossy(&bytes).into_owned();
        ensure_svg(&svg, "etassia")
    }

    pub(super) fn render(
        document_json: &str,
        env: Option<&RenderEnv>,
    ) -> Result<String, RenderError> {
        if let Some(path) = env_value(env, BIN_ENV) {
            if !is_executable_file(Path::new(&path)) {
                return Err(RenderError::unavailable(format!(
                    "etassia executable not found at {path} ({BIN_ENV})"
                )));
            }
            return render_via_cli(document_json, &path, env);
        }
        if let Some(cli) = cli_executable(env) {
            return render_via_cli(document_json, &cli, env);
        }
        Err(RenderError::unavailable(unavailable_message()))
    }
}
