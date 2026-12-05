//! The driver for contracts/v1: one JSON request per line, one JSON reply per line. Test tooling.

use std::io::{self, Write};

use ephemeral::{Error, Step, Store};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Request {
    op: String,
    db: String,
    name: String,
    version: i64,
    steps: Vec<Step>,
    run: String,
    queue: String,
    key: String,
    equal: String,
    state: String,
    after: i64,
    after_id: String,
    limit: i64,
}

fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= chunk.len() {
                char::from(DIGITS[(n >> (18 - 6 * i)) as usize & 63])
            } else {
                '='
            });
        }
    }
    out
}

type Failure = (&'static str, String);

fn refused(e: Error) -> Failure {
    (e.code(), e.to_string())
}

fn answer(store: &mut Option<Store>, r: Request) -> Result<Value, Failure> {
    match r.op.as_str() {
        "open" => {
            if store.is_some() || r.db.is_empty() {
                return Err(("other", "open needs db and no open store".into()));
            }
            *store = Some(Store::open(&r.db).map_err(refused)?);
            return Ok(Value::Null);
        }
        "close" => {
            *store = None;
            return Ok(Value::Null);
        }
        _ => {}
    }
    let s = store.as_ref().ok_or(("not_open", "no open store".to_string()))?;
    let result = match r.op.as_str() {
        "register" => s.register(&r.name, r.version, &r.steps).map(|()| Value::Null),
        "describe" => s.describe(&r.run).map(|x| {
            json!({"id": x.id, "name": x.name, "queue": x.queue, "state": x.state, "version": x.version,
                "step": x.step, "attempt": x.attempt, "due": x.due_millis.to_string(), "value": base64(&x.value),
                "attrs": x.attributes})
        }),
        "history" => s.history(&r.run, r.after, r.limit).map(|events| {
            let events: Vec<Value> = events
                .iter()
                .map(|v| {
                    json!({"sequence": v.sequence, "time": v.time_millis.to_string(), "kind": v.kind, "step": v.step,
                        "data": base64(&v.data)})
                })
                .collect();
            json!({ "events": events })
        }),
        "list" => s
            .list(&r.state, &r.after_id, r.limit)
            .map(|runs| json!({ "runs": runs })),
        "find" => s
            .find_in_state(&r.key, &r.equal, &r.state, &r.after_id, r.limit)
            .map(|runs| json!({ "runs": runs })),
        "next_due" => s
            .next_due(&r.queue)
            .map(|due| json!({ "due": due.map(|d| d.to_string()) })),
        other => return Err(("other", format!("unknown op {other:?}"))),
    };
    result.map_err(refused)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut store = None;
    let mut out = io::stdout().lock();
    for request in serde_json::Deserializer::from_reader(io::stdin().lock()).into_iter::<Request>() {
        let reply = match answer(&mut store, request?) {
            Ok(Value::Null) => json!({"ok": true}),
            Ok(result) => json!({"ok": true, "result": result}),
            Err((code, message)) => json!({"ok": false, "error": code, "message": message}),
        };
        writeln!(out, "{reply}")?;
        out.flush()?;
    }
    Ok(())
}
