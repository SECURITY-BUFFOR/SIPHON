//! Dynamic settings: where a value comes from, how the environment is read, changes made on the
//! settings page. (The settings read once at startup are tested next to their code.)

use serde_json::{Map, Value, json};
use siphon_config::*;

fn request(v: Value) -> Map<String, Value> {
    v.as_object().unwrap().clone()
}

#[test]
fn resolution_order_env_then_database_then_default() {
    let config = Configuration::with_env([("FORGOT_PASSWORD_ENABLED", "false")]);
    // Default.
    assert_eq!(
        config.get_with_source("REMOTE_USER_AUTH_HEADER"),
        Some((json!("Remote-User"), Source::Default))
    );
    // Database beats default.
    config.set_db_values([
        ("REMOTE_USER_AUTH_HEADER", json!("X-User")),
        ("FORGOT_PASSWORD_ENABLED", json!(true)),
    ]);
    assert_eq!(
        config.get_with_source("REMOTE_USER_AUTH_HEADER"),
        Some((json!("X-User"), Source::Database))
    );
    // Environment beats database.
    assert_eq!(
        config.get_with_source("FORGOT_PASSWORD_ENABLED"),
        Some((json!(false), Source::Environment))
    );
    assert!(config.is_set_in_env("FORGOT_PASSWORD_ENABLED"));
    assert!(!config.is_set_in_env("REMOTE_USER_AUTH_HEADER"));
    // Reloading replaces the database layer.
    config.set_db_values(Vec::<(String, Value)>::new());
    assert_eq!(
        config.source("REMOTE_USER_AUTH_HEADER"),
        Some(Source::Default)
    );
    assert_eq!(config.source("NOPE"), None);
    assert_eq!(config.get("NOPE"), Value::Null);
}

#[test]
fn stored_values_of_the_wrong_shape_are_ignored_and_reported() {
    let config = Configuration::default();
    config.set_db_values([
        ("LOCAL_USER_AUTH_ENABLED", json!("no")),
        ("REMOTE_USER_AUTH_HEADER", json!(7)),
    ]);
    assert!(config.get_bool("LOCAL_USER_AUTH_ENABLED"));
    assert_eq!(
        config.get_str("REMOTE_USER_AUTH_HEADER").as_deref(),
        Some("Remote-User")
    );
    assert_eq!(config.problems().len(), 2, "{:?}", config.problems());
}

/// A key of AXIOM.
const KEY: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

#[test]
fn environment_values_are_parsed_by_kind() {
    let cases = [
        ("FORGOT_PASSWORD_ENABLED", "TRUE", Some(json!(true))),
        ("FORGOT_PASSWORD_ENABLED", "1", Some(json!(true))),
        ("FORGOT_PASSWORD_ENABLED", "yes", Some(json!(true))),
        ("FORGOT_PASSWORD_ENABLED", "On", Some(json!(true))),
        ("LOCAL_USER_AUTH_ENABLED", "false", Some(json!(false))),
        ("LOCAL_USER_AUTH_ENABLED", "0", Some(json!(false))),
        ("LOCAL_USER_AUTH_ENABLED", "no", Some(json!(false))),
        ("LOCAL_USER_AUTH_ENABLED", "OFF", Some(json!(false))),
        ("LOCAL_USER_AUTH_ENABLED", "n", Some(json!(false))),
        ("FORGOT_PASSWORD_ENABLED", "maybe", None),
        ("FORGOT_PASSWORD_ENABLED", "2", None),
        (
            "OIDC_AUTHLIB_OAUTH_CLIENTS",
            "{\"p\": {\"client_id\": \"c\"}}",
            Some(json!("{\"p\": {\"client_id\": \"c\"}}")),
        ),
        ("OIDC_AUTHLIB_OAUTH_CLIENTS", "{not json", None),
        ("REMOTE_USER_AUTH_HEADER", " X-User ", Some(json!("X-User"))),
        ("AXIOM_PLUGIN_SECRET", KEY, Some(json!(KEY))),
        ("AXIOM_PLUGIN_SECRET", "siphon", None),
    ];
    for (id, raw, want) in cases {
        let config = Configuration::with_env([(id, raw)]);
        match want {
            Some(v) => {
                assert_eq!(
                    config.get_with_source(id),
                    Some((v, Source::Environment)),
                    "{id}={raw}"
                );
                assert!(config.env_problems().is_empty(), "{id}={raw}");
            }
            None => {
                assert_eq!(config.source(id), Some(Source::Default), "{id}={raw}");
                assert!(config.env_problems()[0].starts_with(id), "{id}={raw}");
            }
        }
    }
    // Empty values count as unset.
    let config = Configuration::with_env([("LOCAL_USER_AUTH_ENABLED", "  ")]);
    assert_eq!(
        config.source("LOCAL_USER_AUTH_ENABLED"),
        Some(Source::Default)
    );
    assert!(config.env_problems().is_empty());
}

#[test]
fn json_settings_are_read_as_json() {
    let config = Configuration::default();
    assert_eq!(config.get_json("OIDC_AUTHLIB_OAUTH_CLIENTS"), None);
    config.set_db_values([(
        "OIDC_AUTHLIB_OAUTH_CLIENTS",
        json!("{\"azure\": {\"label\": \"Microsoft\"}}"),
    )]);
    assert_eq!(
        config.get_json("OIDC_AUTHLIB_OAUTH_CLIENTS"),
        Some(json!({"azure": {"label": "Microsoft"}}))
    );
    assert_eq!(config.get_str("DEFAULT_AUTH_PROVIDER"), None);
}

#[test]
fn updates_are_validated() {
    let config = Configuration::with_env([("LOCAL_USER_AUTH_ENABLED", "true")]);
    type Case = (
        Value,
        Result<Vec<(&'static str, Option<Value>)>, Vec<&'static str>>,
    );
    let cases: Vec<Case> = vec![
        (
            json!({"FORGOT_PASSWORD_ENABLED": true}),
            Ok(vec![("FORGOT_PASSWORD_ENABLED", Some(json!(true)))]),
        ),
        (
            json!({"FORGOT_PASSWORD_ENABLED": null}),
            Ok(vec![("FORGOT_PASSWORD_ENABLED", None)]),
        ),
        (
            json!({"FORGOT_PASSWORD_ENABLED": "true"}),
            Err(vec!["FORGOT_PASSWORD_ENABLED"]),
        ),
        (
            json!({"OIDC_AUTHLIB_OAUTH_CLIENTS": "{oops"}),
            Err(vec!["OIDC_AUTHLIB_OAUTH_CLIENTS"]),
        ),
        (
            json!({"OIDC_AUTHLIB_OAUTH_CLIENTS": "{\"p\": {}}"}),
            Ok(vec![(
                "OIDC_AUTHLIB_OAUTH_CLIENTS",
                Some(json!("{\"p\": {}}")),
            )]),
        ),
        // A secret sent back as it was shown stays unchanged.
        (
            json!({"OIDC_AUTHLIB_OAUTH_CLIENTS": SECRET_PLACEHOLDER}),
            Ok(vec![]),
        ),
        (json!({"NOT_A_SETTING": 1}), Err(vec!["NOT_A_SETTING"])),
        // Set in the environment: read-only here.
        (
            json!({"LOCAL_USER_AUTH_ENABLED": false}),
            Err(vec!["LOCAL_USER_AUTH_ENABLED"]),
        ),
        (
            json!({"REMOTE_USER_AUTH_ENABLED": true, "NOT_A_SETTING": 1, "REMOTE_USER_AUTH_HEADER": 2}),
            Err(vec!["NOT_A_SETTING", "REMOTE_USER_AUTH_HEADER"]),
        ),
    ];
    for (req, want) in cases {
        let got = config.validate_update(&request(req.clone()));
        match (got, want) {
            (Ok(changes), Ok(want)) => {
                let got: Vec<(&str, Option<Value>)> = changes
                    .iter()
                    .map(|c| (c.id.as_str(), c.value.clone()))
                    .collect();
                assert_eq!(got, want, "{req}");
            }
            (Err(errors), Err(want)) => {
                let ids: Vec<&str> = errors.0.iter().map(|e| e.setting_id()).collect();
                assert_eq!(ids, want, "{req}");
                let fields = errors.to_field_errors();
                for id in want {
                    assert!(
                        fields[id][0].as_str().is_some_and(|m| !m.is_empty()),
                        "{req}"
                    );
                }
            }
            (got, want) => panic!("{req}: got {got:?}, want {want:?}"),
        }
    }
    // Validation does not change anything.
    assert_eq!(
        config.source("FORGOT_PASSWORD_ENABLED"),
        Some(Source::Default)
    );
}

#[test]
fn accepted_changes_apply_and_a_reset_returns_to_the_default() {
    let config = Configuration::default();
    let change = |v: Value| config.apply(&config.validate_update(&request(v)).unwrap());
    change(json!({"FORGOT_PASSWORD_ENABLED": true}));
    assert!(config.get_bool("FORGOT_PASSWORD_ENABLED"));
    change(json!({"FORGOT_PASSWORD_ENABLED": null}));
    assert!(!config.get_bool("FORGOT_PASSWORD_ENABLED"));
}

#[test]
fn api_views_describe_every_setting_and_hide_secrets() {
    let config = Configuration::with_env([("FORGOT_PASSWORD_ENABLED", "yes")]);
    config.set_db_values([(
        "OIDC_AUTHLIB_OAUTH_CLIENTS",
        json!("{\"p\": {\"client_secret\": \"s3cr3t\"}}"),
    )]);
    let values = config.values_json();
    assert_eq!(
        values["OIDC_AUTHLIB_OAUTH_CLIENTS"],
        json!(SECRET_PLACEHOLDER)
    );
    assert!(!Value::Object(values.clone()).to_string().contains("s3cr3t"));
    assert_eq!(values["FORGOT_PASSWORD_ENABLED"], json!(true));

    let definition = config.definition_json();
    let ids: Vec<&str> = definition
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        [
            "LOCAL_USER_AUTH_ENABLED",
            "FORGOT_PASSWORD_ENABLED",
            "DEFAULT_AUTH_PROVIDER",
            "DEFAULT_REAUTH_PROVIDER",
            "OIDC_AUTHLIB_OAUTH_CLIENTS",
            "REMOTE_USER_AUTH_ENABLED",
            "REMOTE_USER_AUTH_HEADER",
            "AXIOM_PLUGIN_SECRET",
        ]
    );
    assert_eq!(values.len(), ids.len());
    let forgot = &definition[1];
    assert_eq!(forgot["type"], "boolean");
    assert_eq!(forgot["read_only"], true);
    assert_eq!(forgot["default"], false);
    assert!(!forgot["label"].as_str().unwrap().is_empty());
    assert!(!forgot["help"].as_str().unwrap().is_empty());
    assert_eq!(definition[4]["secret"], true);
    assert_eq!(definition[4]["read_only"], false);
    assert_eq!(definition[7]["type"], "text");
    assert_eq!(definition[7]["secret"], true);

    // An unset secret shows as unset, not as the placeholder.
    assert_eq!(
        Configuration::default().values_json()["OIDC_AUTHLIB_OAUTH_CLIENTS"],
        Value::Null
    );
}
