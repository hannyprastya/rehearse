#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Every vector must read as its type and write back to the same JSON.

use std::path::Path;

use rehearse_protocol::{Action, DriverEvent, Hello, RpcMessage, Settled, Tree};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

fn round_trip<T: DeserializeOwned + Serialize>(json: &Value) -> Value {
    let typed: T = serde_json::from_value(json.clone()).unwrap();
    serde_json::to_value(typed).unwrap()
}

/// Numbers compare by value, so `1280` and `1280.0` are the same.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(a, b)| same(a, b)),
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same(v, w)))
        }
        _ => a == b,
    }
}

#[test]
fn every_vector_round_trips() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("vectors");
    let mut seen = 0;
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let vector: Value = serde_json::from_str(&text).unwrap();
        let json = &vector["json"];
        let back = match vector["type"].as_str().unwrap() {
            "hello" => round_trip::<Hello>(json),
            "tree" => round_trip::<Tree>(json),
            "action" => round_trip::<Action>(json),
            "event" => round_trip::<DriverEvent>(json),
            "settled" => round_trip::<Settled>(json),
            "rpc" => round_trip::<RpcMessage>(json),
            other => panic!("{}: unknown type {other}", path.display()),
        };
        assert!(same(json, &back), "{}:\n  wrote {back}\n  read  {json}", path.display());
        seen += 1;
    }
    assert!(seen >= 10, "only {seen} vectors found");
}

#[test]
fn an_unknown_field_is_ignored() {
    let json = serde_json::json!({ "action": "tap", "node": 1, "pressure": 0.5 });
    let action: Action = serde_json::from_value(json).unwrap();
    assert_eq!(action.name(), "tap");
}

#[test]
fn notifications_become_events() {
    let msg: RpcMessage = serde_json::from_value(serde_json::json!({
        "jsonrpc": "2.0", "method": "log", "params": { "level": "info", "message": "hi" }
    }))
    .unwrap();
    assert!(msg.is_notification());
    assert!(matches!(msg.as_event(), Some(DriverEvent::Log { .. })));
}

#[test]
fn the_rehearse_code_is_read_from_data() {
    let msg: RpcMessage = serde_json::from_value(serde_json::json!({
        "jsonrpc": "2.0", "id": 1, "error": { "code": -32000, "message": "gone", "data": { "code": "stale_ref" } }
    }))
    .unwrap();
    assert_eq!(msg.error.unwrap().rehearse_code(), Some(rehearse_protocol::ErrorCode::StaleRef));
}
