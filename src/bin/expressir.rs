//! The standalone expressir CLI (#645): the core engines as
//! subcommands over files and stdin. Std-only argument dispatch —
//! no new dependencies. Every subcommand reads EXPRESS (or Part 21)
//! content from files or `-` (stdin) and writes to stdout.
//!
//! Subcommands:
//! - `parse <file>`      — the model-hash wire (JSON)
//! - `format <file>`     — the rendered EXPRESS text
//! - `check <file>`      — the checker findings (JSON)
//! - `check-sarif <f>`   — the SARIF 2.1.0 report for the findings
//! - `receipt <f>...`    — a clause-cited validation receipt (canonical JSON)
//! - `resolve <file>`    — the resolved wire (JSON)
//! - `lsp-symbols <f>`   — the document-symbol rows (JSON)
//! - `lsp-inventory <f>` — the navigation inventory (JSON)
//! - `p21-parse <file>`  — the P21 inventory (JSON)
//! - `p21-write <file>`  — the verbatim Part 21 round trip
//! - `xref <s> <p21>`    — the eengine-style cross-reference report
//! - `owl <file>`        — the OWL 2 Turtle rendering
//! - `json-schema <f>`   — the JSON Schema 2020-12 document
//! - `shacl <file> [fmt]` — the SHACL 1.0 shapes graph (turtle/jsonld/context)
//! - `jsonld <file>`     — the JSON-LD `@context` document
//! - `expressg <f> [scope] [schema]` — the EXPRESS-G DIM 0.2 document(s)
//! - `expressg-render <dim.json>`    — render a DIM 0.2 document via etassia
//! - `version`           — the engine version

use std::io::Read;

fn read_input(path: &str) -> Result<String, String> {
    if path == "-" {
        let mut buffer = String::new();
        std::io::stdin()
            .read_to_string(&mut buffer)
            .map_err(|e| format!("stdin: {e}"))?;
        return Ok(buffer);
    }
    std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))
}

fn wire_of(path: &str) -> Result<serde_json::Value, String> {
    let source = read_input(path)?;
    let key = if path == "-" { "stdin.exp" } else { path };
    let tree =
        expressir::ParsedTree::parse(&source).map_err(|e| format!("parse failed at {e:?}"))?;
    tree.to_model_json(key)
        .map_err(|e| format!("wire failed: {e:?}"))
}

/// Parses an EXPRESS source into the model wire with the remarks
/// attached (the product pipeline the EXPRESS-G `__expressg` page plan
/// reads).
fn attached_wire_of(path: &str) -> Result<serde_json::Value, String> {
    let source = read_input(path)?;
    let key = if path == "-" { "stdin.exp" } else { path };
    let tree =
        expressir::ParsedTree::parse(&source).map_err(|e| format!("parse failed at {e:?}"))?;
    let mut wire = tree
        .to_model_json(key)
        .map_err(|e| format!("wire failed: {e:?}"))?;
    expressir::attach::attach_tagged_remarks(&mut wire, &source, false);
    expressir::attach::attach_untagged_remarks(&mut wire, &source, false);
    Ok(wire)
}

fn run(args: &[String]) -> Result<String, String> {
    let Some(command) = args.first() else {
        return Ok(usage());
    };
    let rest = &args[1..];
    match command.as_str() {
        "version" => Ok(concat!("expressir ", env!("CARGO_PKG_VERSION"), "\n").to_string()),
        "help" | "--help" | "-h" => Ok(usage().to_string()),
        "parse" => {
            let wire = wire_of(input_path(rest, 0)?)?;
            serde_json::to_string(&wire).map_err(|e| format!("json: {e}"))
        }
        "format" => {
            let wire = wire_of(input_path(rest, 0)?)?;
            Ok(expressir::formatter::format(&wire, false))
        }
        "format-stripped" => {
            let wire = wire_of(input_path(rest, 0)?)?;
            Ok(expressir::formatter::format(&wire, true))
        }
        "check" => {
            let mut wire = wire_of(input_path(rest, 0)?)?;
            let dialect = rest
                .get(1)
                .filter(|d| !d.starts_with('-'))
                .map(String::as_str);
            let notes = expressir::checker::check(&mut wire, dialect);
            let rows: Vec<serde_json::Value> = notes
                .iter()
                .map(|note| {
                    serde_json::json!({
                        "id": note.id,
                        "severity": note.severity,
                        "schema": note.schema,
                        "message": note.message,
                    })
                })
                .collect();
            serde_json::to_string(&rows).map_err(|e| format!("json: {e}"))
        }
        "check-sarif" => {
            let path = input_path(rest, 0)?;
            let source = read_input(path)?;
            let key = if path == "-" { "stdin.exp" } else { path };
            let tree = expressir::ParsedTree::parse(&source)
                .map_err(|e| format!("parse failed at {e:?}"))?;
            let mut wire = tree
                .to_model_json(key)
                .map_err(|e| format!("wire failed: {e:?}"))?;
            let dialect = rest
                .get(1)
                .filter(|d| !d.starts_with('-'))
                .map(String::as_str);
            let mut sources = serde_json::Map::new();
            sources.insert(key.to_string(), serde_json::Value::String(source));
            let options = expressir::sarif::SarifOptions {
                tool_version: None,
                cwd: None,
                sources: Some(serde_json::Value::Object(sources)),
                pretty: true,
            };
            expressir::sarif::check_sarif_for_wire_json(&mut wire, dialect, &options, false)
        }
        "receipt" => {
            let mut dialect: Option<String> = None;
            let mut paths: Vec<String> = Vec::new();
            let mut index = 0;
            while index < rest.len() {
                if rest[index] == "--dialect" {
                    let value = rest
                        .get(index + 1)
                        .ok_or("--dialect needs a value".to_string())?;
                    dialect = Some(value.clone());
                    index += 2;
                } else {
                    paths.push(rest[index].clone());
                    index += 1;
                }
            }
            if paths.is_empty() {
                return Err("receipt needs at least one EXPRESS file".to_string());
            }
            let cwd = std::env::current_dir()
                .ok()
                .map(|p| p.to_string_lossy().into_owned());
            let mut files = Vec::new();
            for path in &paths {
                let source = read_input(path)?;
                let recorded = if path == "-" {
                    "stdin.exp".to_string()
                } else {
                    expressir::receipt::display_path_for(path, cwd.as_deref())
                };
                files.push(serde_json::json!({ "path": recorded, "source": source }));
            }
            let mut input = serde_json::Map::new();
            input.insert("files".into(), serde_json::Value::Array(files));
            if let Some(dialect) = dialect {
                input.insert("dialect".into(), serde_json::Value::String(dialect));
            }
            expressir::receipt::build_receipt_json(&serde_json::Value::Object(input).to_string())
        }
        "resolve" => {
            let mut wire = wire_of(input_path(rest, 0)?)?;
            let fills = expressir::checker::resolve_references(&mut wire);
            let mut wire = wire;
            wire["_gate_fills"] = serde_json::json!(fills);
            serde_json::to_string(&wire).map_err(|e| format!("json: {e}"))
        }
        "lsp-symbols" => {
            let source = read_input(input_path(rest, 0)?)?;
            expressir::lsp::symbols_json(&source)
        }
        "lsp-inventory" => {
            let source = read_input(input_path(rest, 0)?)?;
            expressir::lsp::inventory_json(&source)
        }
        "p21-parse" => {
            let source = read_input(input_path(rest, 0)?)?;
            let population = expressir::population::parse_full_population(&source)?;
            serde_json::to_string(&expressir::population::population_to_json_value(
                &population,
            ))
            .map_err(|e| format!("json: {e}"))
        }
        "p21-write" => {
            let source = read_input(input_path(rest, 0)?)?;
            let population = expressir::population::parse_full_population(&source)?;
            Ok(expressir::population::write_population(&population))
        }
        "xref" => {
            if rest.len() < 2 {
                return Err("xref needs a schema file and a population file".to_string());
            }
            let schema_source = read_input(input_path(rest, 0)?)?;
            let population_source = read_input(input_path(rest, 1)?)?;
            expressir::xref::xref(&schema_source, &population_source)
        }
        "owl" => {
            let wire = wire_of(input_path(rest, 0)?)?;
            expressir::interop::owl_json(&wire.to_string(), "")
        }
        "json-schema" => {
            let wire = wire_of(input_path(rest, 0)?)?;
            let schema = wire
                .get("schemas")
                .and_then(|s| s.as_array())
                .and_then(|s| s.first())
                .cloned()
                .ok_or("no schema in the wire")?;
            expressir::interop::json_schema_json(&schema.to_string())
        }
        "shacl" => {
            let wire = wire_of(input_path(rest, 0)?)?;
            let format = rest.get(1).map(String::as_str).unwrap_or("turtle");
            expressir::interop::shacl_export_json(&wire.to_string(), "", format, true)
        }
        "jsonld" => {
            let wire = wire_of(input_path(rest, 0)?)?;
            expressir::interop::jsonld_context_json(&wire.to_string(), "", true)
        }
        "expressg" => {
            let path = input_path(rest, 0)?;
            let scope = rest.get(1).map(String::as_str).unwrap_or("entity");
            let schema = rest.get(2).map(String::as_str).unwrap_or("");
            let wire = attached_wire_of(path)?;
            let wire_text = wire.to_string();
            match scope {
                "entity" => expressir::interop::expressg::entity_json(&wire_text, schema, None),
                "schema" => expressir::interop::expressg::schema_json(&wire_text, schema, None),
                "pages" => expressir::interop::expressg::pages_json(&wire_text, schema, None),
                other => Err(format!(
                    "unknown expressg scope '{other}' (expected: entity, schema, pages)"
                )),
            }
        }
        "expressg-render" => {
            let document = read_input(input_path(rest, 0)?)?;
            expressir::interop::expressg::render_svg(&document, None)
                .map_err(|err| format!("expressg render [{}]: {}", err.kind.as_str(), err.message))
        }
        other => Err(format!("unknown command '{other}' — run `expressir help`")),
    }
}

fn input_path(args: &[String], index: usize) -> Result<&str, String> {
    args.get(index)
        .map(String::as_str)
        .ok_or_else(|| "missing input file (or '-' for stdin)".to_string())
}

fn usage() -> String {
    r#"expressir — the EXPRESS engine (https://github.com/expressir/expressir-rs)

USAGE:
    expressir <COMMAND> [input] [args]

INPUT:
    a file path, or '-' for stdin

COMMANDS:
    parse <input>            the model-hash wire (JSON)
    format <input>           the rendered EXPRESS text
    format-stripped <input>  the text without remarks
    check <input> [dialect]  the checker findings (JSON)
    check-sarif <input> [d]  the SARIF 2.1.0 report for the findings
    receipt <input>...       a clause-cited validation receipt (canonical JSON;
                             --dialect D selects the ISO 10303-11 edition)
    resolve <input>          the resolved wire with _gate_fills (JSON)
    lsp-symbols <input>      the document-symbol rows (JSON)
    lsp-inventory <input>    the navigation inventory (JSON)
    p21-parse <input>        the Part 21 inventory (JSON)
    p21-write <input>        the verbatim Part 21 round trip
    xref <schema> <p21>      the eengine-style cross-reference report
    owl <input>              the OWL 2 Turtle rendering
    json-schema <input>      the JSON Schema 2020-12 document
    shacl <input> [format]   the SHACL 1.0 shapes graph (turtle/jsonld/context)
    jsonld <input>           the JSON-LD @context document
    expressg <input> [scope] [schema]  the EXPRESS-G DIM 0.2 document(s) (scope: entity|schema|pages)
    expressg-render <dim>    render a DIM 0.2 JSON document to SVG via etassia
    version                  the engine version
    help                     this message
"#
    .to_string()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // The deep stack lives in ParsedTree::parse (parsanol-rs#905): the
    // engine entry grants it for every consumer, this binary included.
    match run(&args) {
        Ok(text) => println!("{text}"),
        Err(message) => {
            eprintln!("expressir: {message}");
            std::process::exit(1);
        }
    }
}
