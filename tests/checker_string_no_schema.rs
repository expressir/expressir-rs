//! eeng check-string-no-schema (#982): a 'SCHEMA.ITEM[.ATTRIBUTE]'
//! string literal whose SCHEMA prefix is not declared in the
//! repository is flagged; known prefixes (including self-qualified
//! literals) are not.

use serde_json::{json, Value};

fn exp_file(source: &str) -> Value {
    expressir::ParsedTree::parse(source)
        .expect("parses")
        .to_model_json("s.exp")
        .expect("wire")
}

#[test]
fn flags_unknown_schema_prefix() {
    let mut wire = exp_file(
        "SCHEMA a;\n\
         ENTITY e;\n\
         \x20 x : STRING;\n\
         WHERE\n\
         \x20 wr1 : TYPEOF(x) <> 'UNKNOWN_SCHEMA.SOME_ENTITY';\n\
         END_ENTITY;\n\
         END_SCHEMA;\n",
    );
    let notes = expressir::checker::check(&mut wire, None);
    assert!(
        notes.iter().any(|n| n.id == "check_string_no_schema"
            && n.severity == "warning"
            && n.schema.as_deref() == Some("a")
            && n.message
                == "string 'UNKNOWN_SCHEMA.SOME_ENTITY' references schema 'UNKNOWN_SCHEMA' which is not declared in the repository"),
        "{notes:?}"
    );
}

#[test]
fn accepts_known_schema_prefix() {
    let a = exp_file(
        "SCHEMA a;\n\
         USE FROM b (thing);\n\
         ENTITY e;\n\
         \x20 x : STRING;\n\
         WHERE\n\
         \x20 wr1 : TYPEOF(x) <> 'B.THING';\n\
         END_ENTITY;\n\
         END_SCHEMA;\n",
    );
    let b = exp_file(
        "SCHEMA b;\n\
         ENTITY thing;\n\
         \x20 y : STRING;\n\
         END_ENTITY;\n\
         END_SCHEMA;\n",
    );
    let mut repo = json!({
        "_class": "Expressir::Model::Repository",
        "files": [a, b],
    });
    let notes = expressir::checker::check(&mut repo, None);
    assert!(
        !notes.iter().any(|n| n.id == "check_string_no_schema"),
        "{notes:?}"
    );
}

#[test]
fn self_qualified_literal_is_not_unknown_schema() {
    let mut wire = exp_file(
        "SCHEMA a;\n\
         ENTITY e;\n\
         \x20 x : STRING;\n\
         WHERE\n\
         \x20 wr1 : TYPEOF(x) <> 'A.E';\n\
         END_ENTITY;\n\
         END_SCHEMA;\n",
    );
    let notes = expressir::checker::check(&mut wire, None);
    assert!(
        notes.iter().any(|n| n.id == "check_self_schema_reference"),
        "{notes:?}"
    );
    assert!(
        !notes.iter().any(|n| n.id == "check_string_no_schema"),
        "{notes:?}"
    );
}
