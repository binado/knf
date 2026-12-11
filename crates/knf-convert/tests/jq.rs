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
fn equality_compares_nested_numbers_by_value() {
    let doc = resolve(
        r#"{
        "a":[1,{"x":2,"y":3}],"b":[1.0,{"y":3.0,"x":2.0}],"c":[1,{"x":2,"y":4}],
        "same":"${.a == .b}","differ":"${.a != .b}","other":"${.a == .c}",
        "keys":"${.a[1] == .b[1]}"
    }"#,
    );
    let o = doc.as_object().unwrap();
    assert_eq!(o["same"], Value::Bool(true));
    assert_eq!(o["differ"], Value::Bool(false));
    assert_eq!(o["other"], Value::Bool(false));
    assert_eq!(o["keys"], Value::Bool(true));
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
        fn lookup(&self, key: &str) -> Option<std::ffi::OsString> {
            (key == "TOKEN").then(|| "secret] // .password".into())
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

fn with_context(doc: &str, context: &str) -> Result<Value, knf::InterpError> {
    interpolate(
        json(doc),
        &InterpolationOptions::new().with_context(Some(&json(context))),
    )
}

#[test]
fn a_fallback_never_contradicts_the_value_it_decides() {
    let err = merge_with_interpolation(
        [
            json(r#"{"cfg":{"name":"prod"}}"#),
            json(
                r#"{"cfg":"${.profiles[.cfg.name // \"dev\"]}","profiles":{"dev":{"r":1},"prod":{"r":5}}}"#,
            ),
        ],
        &MergeOptions::default(),
        &InterpolationOptions::new(),
    )
    .unwrap_err();
    assert!(err.to_string().starts_with("reference cycle"), "{err}");
    assert!(failure_in(r#"{"a":"${.a.y // .b}","b":{"y":5}}"#).starts_with("reference cycle"));
    // Consistent: `a` resolves to a value without `y`.
    assert_eq!(resolve(r#"{"a":"${.a.y // 2}"}"#), json(r#"{"a":2}"#));
}

fn failure_in(doc: &str) -> String {
    interpolate(json(doc), &InterpolationOptions::new())
        .unwrap_err()
        .to_string()
}

#[test]
fn context_fallback_ignores_how_a_path_is_written() {
    let context = r#"{"server":{"port":9000}}"#;
    for expr in [
        ".server.port // 80",
        ".server | .port // 80",
        "(.server).port // 80",
        ".server | .port",
    ] {
        let doc = format!(r#"{{"server":{{"host":"h"}},"port":"${{{expr}}}"}}"#);
        let out = with_context(&doc, context).unwrap();
        assert_eq!(
            out.as_object().unwrap()["port"],
            Value::Integer(9000),
            "{expr}"
        );
    }
}

#[test]
fn only_a_missing_lookup_takes_the_default() {
    let doc = r#"{"workers":2,"off":false,"a":"${.absent // 1}","b":"${.absent.deeper // 2}","c":"${.off // 3}"}"#;
    let out = resolve(doc);
    let o = out.as_object().unwrap();
    for (key, n) in [("a", 1), ("b", 2), ("c", 3)] {
        assert_eq!(o[key], Value::Integer(n), "{key}");
    }
    for expr in [
        "(.workers * .thread) // 1",
        ".data[.typo] // 1",
        "(.typo | tonumber) // 1",
        ".items | map(.x) // 1",
    ] {
        let doc = format!(r#"{{"workers":2,"data":{{}},"items":[{{}}],"result":"${{{expr}}}"}}"#);
        assert!(
            failure_in(&doc).starts_with("unresolved reference"),
            "{expr}: {}",
            failure_in(&doc)
        );
    }
}

#[cfg(unix)]
#[test]
fn a_non_utf8_variable_is_an_error_not_unset() {
    use std::os::unix::ffi::OsStringExt;
    struct Bytes;
    impl knf::Env for Bytes {
        fn lookup(&self, _: &str) -> Option<std::ffi::OsString> {
            Some(std::ffi::OsString::from_vec(vec![0xff]))
        }
    }
    let err = interpolate(
        json(r#"{"a":"${$ENV.X // \"fallback\"}"}"#),
        &InterpolationOptions {
            context: None,
            env: &Bytes,
        },
    )
    .unwrap_err();
    assert!(err.to_string().contains("not valid UTF-8"), "{err}");
}

/// `v0` refers to `v1`, and so on; `rev` lists the referents first.
fn chain(links: usize, link: impl Fn(usize) -> String, rev: bool) -> Value {
    let mut fields: Vec<(String, Value)> = (0..links)
        .map(|i| (format!("v{i}"), Value::String(link(i + 1))))
        .collect();
    fields.push((format!("v{links}"), Value::Integer(1)));
    if rev {
        fields.reverse();
    }
    Value::Object(fields.into_iter().collect())
}

#[test]
fn the_dependency_limit_does_not_depend_on_key_order() {
    type Link = fn(usize) -> String;
    let cases: [(&str, Link, usize); 4] = [
        ("alias", |i| format!("${{.v{i}}}"), 120),
        ("tonumber", |i| format!("${{.v{i} | tonumber}}"), 60),
        ("sum", |i| format!("${{.v{i} + 0}}"), 60),
        ("template", |i| format!("x${{.v{i}}}"), 120),
    ];
    // Each case's links fit; four times as many do not.
    for (name, link, links) in cases {
        for rev in [false, true] {
            let ok = interpolate(chain(links, link, rev), &InterpolationOptions::new());
            assert!(ok.is_ok(), "{name} rev={rev}: {}", ok.unwrap_err());
            let err = interpolate(chain(links * 4, link, rev), &InterpolationOptions::new())
                .unwrap_err()
                .to_string();
            assert!(
                err.contains("dependency depth limit"),
                "{name} rev={rev}: {err}"
            );
            assert_eq!(err.lines().count(), 2, "{name} rev={rev}: {err}");
        }
    }
}

#[test]
fn deep_expressions_at_the_dependency_limit_fit_on_the_stack() {
    let nested = |i| {
        let depth = 14;
        format!(
            "${{{}.v{i} | tonumber{}}}",
            "(".repeat(depth),
            ") + 0".repeat(depth)
        )
    };
    for rev in [false, true] {
        // Run on a thread with the default test stack size.
        let doc = chain(64, nested, rev);
        let out =
            std::thread::spawn(move || interpolate(doc, &InterpolationOptions::new()).map(|_| ()))
                .join()
                .expect("no stack overflow");
        assert!(out.is_ok(), "rev={rev}: {}", out.unwrap_err());
    }
}

#[test]
fn many_aliases_of_a_large_value_fit_the_budget() {
    let mut fields = vec![(
        "big".to_owned(),
        Value::Array(vec![Value::Integer(1); 20_000]),
    )];
    fields.extend((0..60).map(|i| (format!("a{i}"), Value::String("${.big}".into()))));
    let out = interpolate(
        Value::Object(fields.into_iter().collect()),
        &InterpolationOptions::new(),
    );
    assert!(out.is_ok(), "{}", out.unwrap_err());
}

#[test]
fn a_spent_budget_is_reported_once() {
    let Value::Object(mut fields) = json("{}") else {
        unreachable!()
    };
    fields.insert("v0".into(), Value::String("x".repeat(1024)));
    for i in 0..30 {
        fields.insert(
            format!("v{}", i + 1),
            Value::String(format!("${{.v{i} + .v{i}}}")),
        );
        fields.insert(format!("copy{i}"), Value::String(format!("${{.v{i}}}")));
    }
    let err = interpolate(Value::Object(fields), &InterpolationOptions::new())
        .unwrap_err()
        .to_string();
    assert!(err.contains("allocation limit"), "{err}");
    assert_eq!(err.lines().count(), 2, "{err}");
}

#[test]
fn chained_defaults_fall_through_every_missing_lookup() {
    assert_eq!(
        resolve(
            r#"{"x":"${.a // .b // \"d\"}","y":"${$ENV.KNF_UNSET_X // $ENV.KNF_UNSET_Y // 1}"}"#
        ),
        json(r#"{"x":"d","y":1}"#)
    );
    assert_eq!(
        resolve(r#"{"x":"${.a // .b // 1}","b":2}"#),
        json(r#"{"x":2,"b":2}"#)
    );
    assert!(failure("(.a + 1) // .b // 1").contains("unresolved"));
}

#[test]
fn numbers_follow_jq_remainder_and_overflow() {
    let doc = resolve(
        r#"{"rem":"${5.5 % 2}","neg":"${-18446744073709551615}","big":"${18446744073709551615 * 2}"}"#,
    );
    let o = doc.as_object().unwrap();
    assert_eq!(o["rem"], Value::Integer(1));
    assert_eq!(o["neg"], Value::Float(-18_446_744_073_709_551_615.0));
    assert_eq!(o["big"], Value::Float(36_893_488_147_419_103_230.0));
    assert!(failure("5 % 0.5").contains("division by zero"));
}

#[test]
fn indexing_a_template_is_a_type_error_not_a_cycle() {
    let err = interpolate(
        json(r#"{"s":"x${.e}","e":"${.s.k // 0}"}"#),
        &InterpolationOptions::new(),
    )
    .unwrap_err()
    .to_string();
    assert!(!err.contains("cycle"), "{err}");
}
