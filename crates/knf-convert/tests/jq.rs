//! End-to-end expression behavior over the native value graph.
use knf::{InterpolationOptions, MergeOptions, Value, interpolate, merge_with_interpolation};
use knf_convert::InputFormat;

fn json(s: &str) -> Value {
    InputFormat::Json.parse_document(s).unwrap()
}
fn resolve(s: &str) -> Value {
    interpolate(json(s), &InterpolationOptions::new()).unwrap()
}
fn failure(expr: &str) -> String {
    let doc = Value::Object([("result".into(), Value::String(format!("${{{expr}}}")))].into());
    interpolate(doc, &InterpolationOptions::new())
        .unwrap_err()
        .to_string()
}

#[test]
fn arithmetic_and_lazy_conditionals() {
    let doc = resolve(
        r#"{
        "batch":"${.workers * .size + 1}",
        "workers":4,"size":32,
        "label":"run-${if .batch >= 100 and .workers != 0 then .batch else .label end}",
        "fraction":"${-(1 + 2) / 2}",
        "index":"${.tags[(.workers - 1) % 2]}","tags":["a","b"],
        "name":"${.tags | join(\"}\")}",
        "literal":"${\"a\" + \"b\"}"
    }"#,
    );
    let o = doc.as_object().unwrap();
    assert_eq!(o["batch"], Value::Integer(129));
    assert_eq!(o["label"].as_str(), Some("run-129"));
    assert_eq!(o["fraction"], Value::Float(-1.5));
    assert_eq!(o["index"].as_str(), Some("b"));
    assert_eq!(o["name"].as_str(), Some("a}b"));
    assert_eq!(o["literal"].as_str(), Some("ab"));
}

#[test]
fn fallback_is_lazy_and_context_precedes_defaults() {
    let context = json(r#"{"missing":3,"disabled":9,"nothing":9,"broken":"${.unknown}"}"#);
    let doc = json(
        r#"{
        "disabled":false,"nothing":null,"zero":0,"empty":"",
        "a":"${.disabled // 1}","b":"${.nothing // 2}","c":"${.missing // 4}",
        "d":"${.absent // 5}","e":"${.zero // .e}","f":"${.empty // .broken}"
    }"#,
    );
    let out = interpolate(
        doc,
        &InterpolationOptions::new().with_context(Some(&context)),
    )
    .unwrap();
    let o = out.as_object().unwrap();
    for (key, n) in [("a", 1), ("b", 2), ("c", 3), ("d", 5), ("e", 0)] {
        assert_eq!(o[key], Value::Integer(n));
    }
    assert_eq!(o["f"].as_str(), Some(""));
    let wrong = interpolate(
        json(r#"{"n":2,"a":"${.n.key // 1}"}"#),
        &InterpolationOptions::new(),
    )
    .unwrap_err();
    assert!(wrong.to_string().contains("invalid index"));
    assert!(failure(".result // 1").contains("cycle"));
    assert!(failure("(1 / 0) // 1").contains("division by zero"));
    assert!(failure("(\"x\" | tonumber) // 1").contains("invalid number"));
}

#[test]
fn pipes_use_local_input_and_only_read_selected_fields() {
    let context = json(
        r#"{"servers":[{"enabled":true,"host":"a","other":"${.missing}"},{"enabled":false,"host":"${.missing}"}]}"#,
    );
    let doc = json(
        r#"{"hosts":"${.servers | map(select(.enabled) | .host)}","n":"${.servers | length}","empty":"${.servers | map(select(false))}"}"#,
    );
    let out = interpolate(
        doc,
        &InterpolationOptions::new().with_context(Some(&context)),
    )
    .unwrap();
    assert_eq!(out, json(r#"{"hosts":["a"],"n":2,"empty":[]}"#));
    let out = resolve(
        r#"{"xs":[[1,2],[3]],"ys":"${.xs | map(map(. * 2))}","z":"${.ys | map(length) | join(\",\")}"}"#,
    );
    assert_eq!(out.as_object().unwrap()["z"].as_str(), Some("2,1"));
}

#[test]
fn fallback_preserves_lazy_inheritance() {
    let context = json(r#"{"defaults":{"bad":"${.missing}","x":1}}"#);
    let out = merge_with_interpolation(
        [
            json(r#"{"worker":"${.defaults // .missing}"}"#),
            json(r#"{"worker":{"bad":2}}"#),
        ],
        &MergeOptions::default(),
        &InterpolationOptions::new().with_context(Some(&context)),
    )
    .unwrap();
    assert_eq!(out, json(r#"{"worker":{"bad":2,"x":1}}"#));
}

#[test]
fn migration_is_unambiguous() {
    let out = resolve(
        r#"{"true":8,"1+2":4,"a":"${true}","b":"${1+2}","c":"${.[\"true\"]}","d":"${.[\"1+2\"]}"}"#,
    );
    assert_eq!(
        out,
        json(r#"{"true":8,"1+2":4,"a":true,"b":3,"c":8,"d":4}"#)
    );
    assert!(failure("foo").contains(".key"));
    assert!(failure("env:PORT").contains("$ENV"));
}

#[test]
fn excluded_syntax_and_empty_outputs_are_errors() {
    for expr in [
        "def f: f; f",
        "..",
        "repeat(1)",
        "range(0;1;0)",
        "[1]",
        "{x:1}",
        ".[]",
        ".a, .b",
        "$ENV",
        "$x",
        ". as $x | $x",
        "if true then 1 else recurse end",
        "select(false)",
        ".a.${b}",
        "reduce .[] as $x (0; .+$x)",
    ] {
        let err = failure(expr);
        assert!(err.contains("result:"), "{expr}: {err}");
    }
}

#[test]
fn repeated_doubling_is_bounded_across_references() {
    let Value::Object(mut fields) = json("{}") else {
        unreachable!()
    };
    fields.insert("v0".into(), Value::String("x".into()));
    for i in 0..30 {
        fields.insert(
            format!("v{}", i + 1),
            Value::String(format!("${{.v{i} + .v{i}}}")),
        );
    }
    let err = interpolate(Value::Object(fields), &InterpolationOptions::new())
        .unwrap_err()
        .to_string();
    assert!(err.contains("allocation limit"), "{err}");
}

#[test]
fn collection_work_is_bounded_even_when_output_is_small() {
    let filter = format!("${{.xs | map(.{}) | length}}", " + 1".repeat(26));
    let doc = Value::Object(
        [
            ("xs".into(), Value::Array(vec![Value::Integer(0); 20_000])),
            ("result".into(), Value::String(filter.clone())),
        ]
        .into(),
    );
    let err = interpolate(doc, &InterpolationOptions::new())
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("result: evaluation work limit exceeded"),
        "{err}"
    );
    assert!(err.contains(&filter));
}

#[test]
fn environment_text_is_never_injected_into_code_or_diagnostics() {
    struct Secret;
    impl knf::Env for Secret {
        fn lookup(&self, key: &str) -> Option<String> {
            (key == "TOKEN").then(|| "secret] // .password".to_owned())
        }
    }
    let doc = json(r#"{"bad":"${$ENV.TOKEN | tonumber}","absent":"${.data[$ENV.TOKEN]}"}"#);
    let error = interpolate(
        doc,
        &InterpolationOptions {
            context: None,
            env: &Secret,
        },
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("invalid number"));
    assert!(error.contains(".data[$ENV.TOKEN]"));
    assert!(!error.contains("secret"));
}
