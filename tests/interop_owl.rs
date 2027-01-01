//! OWL 2 export scope (expressir#1089): rules, subtype constraints,
//! derived/inverse attributes and aggregate bounds over the wire.

fn wire(source: &str, path: &str) -> serde_json::Value {
    expressir::ParsedTree::parse(source)
        .expect("parse")
        .to_model_json(path)
        .expect("wire")
}

const DEMO: &str = r#"
SCHEMA owl_demo;
TYPE bounded = LIST [1:3] OF UNIQUE INTEGER;
END_TYPE;
ENTITY base ABSTRACT SUPERTYPE OF (ONEOF(left, right));
  code : INTEGER;
  sizes : ARRAY [2:4] OF OPTIONAL UNIQUE REAL;
INVERSE
  links : SET [0:?] OF link FOR target;
UNIQUE
  UR1 : code;
WHERE
  WR1 : code > 0;
END_ENTITY;
ENTITY left SUBTYPE OF (base);
  base_ref : base;
END_ENTITY;
ENTITY right SUBTYPE OF (base);
END_ENTITY;
ENTITY link;
  target : base;
END_ENTITY;
ENTITY owner;
  base_ref : base;
DERIVE
  label : STRING := 'x';
END_ENTITY;
SUBTYPE_CONSTRAINT sc FOR base;
  TOTAL_OVER (left, right);
  ONEOF (left, right);
END_SUBTYPE_CONSTRAINT;
RULE global_check FOR (base);
WHERE
  WR1 : TRUE;
END_RULE;
END_SCHEMA;
"#;

#[test]
fn owl_exports_full_scope_constructs() {
    let file = wire(DEMO, "owl_demo.exp");
    let schema = file["schemas"][0].clone();

    let owl =
        expressir::interop::owl_json(&schema.to_string(), "https://example.org/x#").expect("owl");

    for expected in [
        "@prefix express: <https://expressir.org/owl/express#> .",
        "owl:disjointUnionOf ( ex:left ex:right )",
        "express:supertypeExpression \"ONEOF(left, right)\"",
        "express:subtypeConstraint ex:subtype_constraint_sc",
        "express:whereRule ex:base_where_WR1",
        "ex:base_where_WR1 a express:WhereRule, owl:NamedIndividual",
        "express:expression \"code > 0\"",
        "express:uniqueRule ex:base_unique_UR1",
        "owl:hasKey ( ex:code )",
        "ex:sizes a owl:ObjectProperty ;",
        "express:aggregateKind \"ARRAY\"",
        "express:lowerBound \"2\"^^xsd:nonNegativeInteger",
        "express:upperBound \"4\"^^xsd:nonNegativeInteger",
        "express:elementOptional \"true\"^^xsd:boolean",
        "ex:label a owl:DatatypeProperty, owl:FunctionalProperty",
        "rdfs:comment \"EXPRESS DERIVED\"",
        "ex:links a owl:ObjectProperty, owl:InverseFunctionalProperty",
        "owl:inverseOf ex:target",
        "rdfs:comment \"EXPRESS INVERSE\"",
        "express:subtypeConstraint ex:subtype_constraint_sc ;",
        "express:rule ex:rule_global_check",
        "ex:rule_global_check_where_WR1 a express:WhereRule",
    ] {
        assert!(owl.contains(expected), "missing {expected:?} in:\n{owl}");
    }

    let again =
        expressir::interop::owl_json(&schema.to_string(), "https://example.org/x#").expect("owl");
    assert_eq!(owl, again);
}

#[test]
fn owl_keeps_the_legacy_output_when_no_new_construct_is_present() {
    let file = wire(
        "SCHEMA simple; TYPE measure = REAL; END_TYPE; \
         ENTITY e; name : STRING; weight : OPTIONAL measure; END_ENTITY; \
         ENTITY sub SUBTYPE OF (e); END_ENTITY; END_SCHEMA;",
        "simple.exp",
    );
    let schema = file["schemas"][0].clone();
    let owl = expressir::interop::owl_json(&schema.to_string(), "").expect("owl");
    assert!(owl.contains("@prefix ex: <https://expressir.org/owl/simple#> ."));
    assert!(
        owl.contains("ex:sub a owl:Class ;\n    rdfs:label \"sub\" ;\n    rdfs:subClassOf ex:e .")
    );
    assert!(owl.contains("ex:weight a owl:DatatypeProperty ;"));
    assert!(owl.contains("rdfs:comment \"OPTIONAL\""));
    assert!(!owl.contains("@prefix express:"));
}

#[test]
fn owl_resolves_referenced_items_from_the_repository_wire() {
    let mut main = wire(
        "SCHEMA main_schema; \
         REFERENCE FROM other_schema (role_entity); \
         ENTITY holder; \
         DERIVE target : role_entity := SELF; \
         END_ENTITY; END_SCHEMA;",
        "main.exp",
    );
    let other = wire(
        "SCHEMA other_schema; ENTITY role_entity; END_ENTITY; END_SCHEMA;",
        "other.exp",
    );
    main["schemas"]
        .as_array_mut()
        .expect("schemas")
        .push(other["schemas"][0].clone());

    let full =
        expressir::interop::owl_json(&main.to_string(), "https://example.org/x#").expect("owl");
    assert!(
        full.contains("ex:target a owl:ObjectProperty"),
        "imported entity type should be an object property:\n{full}"
    );

    let single =
        expressir::interop::owl_json(&main["schemas"][0].to_string(), "https://example.org/x#")
            .expect("owl");
    assert!(single.contains("ex:target a owl:DatatypeProperty"));
}
