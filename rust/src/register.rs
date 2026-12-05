use std::collections::{BTreeMap, HashMap};

use rusqlite::params;
use serde::Deserialize;

use crate::{gojson, Error, Store};

/// The longest timer or retry delay, in milliseconds.
const MAX_MILLIS: i64 = 315_360_000_000;

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Step {
    #[serde(rename = "retry_delays_ms")]
    pub retry_delays: Vec<i64>,
    pub label: String,
    pub next: String,
    pub field: String,
    pub cases: BTreeMap<String, String>,
    pub default: String,
    pub children: Vec<Child>,
    pub kind: String,
    pub name: String,
    pub millis: i64,
    pub attempts: i64,
    #[serde(rename = "backoff_ms")]
    pub backoff_millis: i64,
}

/// An immutable workflow. An empty queue inherits the parent's queue.
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Child {
    pub name: String,
    pub version: i64,
    pub queue: String,
}

fn invalid<T>(message: impl Into<String>) -> Result<T, Error> {
    Err(Error::Invalid(message.into()))
}

fn validate_graph(steps: &[Step]) -> Result<(), Error> {
    let mut labels = HashMap::new();
    for (i, x) in steps.iter().enumerate() {
        if !x.label.is_empty() && (x.label == "$end" || labels.insert(x.label.as_str(), i).is_some()) {
            return invalid(format!("invalid or duplicate label {:?}", x.label));
        }
    }
    for (i, x) in steps.iter().enumerate() {
        let mut targets: Vec<&str> = Vec::new();
        if !x.next.is_empty() {
            targets.push(&x.next);
        }
        if x.kind == "switch" {
            if x.field.is_empty() || x.default.is_empty() || x.cases.is_empty() || !x.next.is_empty() {
                return invalid("switch needs field, cases, default and no next");
            }
            targets.push(&x.default);
            targets.extend(x.cases.values().map(String::as_str));
        } else if !x.cases.is_empty() || !x.default.is_empty() || !x.field.is_empty() {
            return invalid("branch fields require switch");
        }
        for target in targets {
            if target != "$end" && labels.get(target).is_none_or(|&j| j <= i) {
                return invalid(format!("step {i} needs a forward target, got {target:?}"));
            }
        }
        match x.kind.as_str() {
            "child" if x.children.len() != 1 => return invalid("child step needs one child"),
            "parallel" if x.children.is_empty() || x.children.len() > 64 => {
                return invalid("parallel needs 1..64 children")
            }
            "child" | "parallel" => {}
            _ if !x.children.is_empty() => return invalid("unexpected children"),
            _ => {}
        }
        if x.children.iter().any(|c| c.name.is_empty() || c.version < 1) {
            return invalid("child needs name and version");
        }
    }
    Ok(())
}

fn validate_step(x: &Step) -> Result<(), Error> {
    if !x.retry_delays.is_empty() {
        if x.kind != "activity" || x.retry_delays.len() as i64 != x.attempts.wrapping_sub(1) || x.backoff_millis != 0 {
            return invalid("retry_delays_ms needs one delay per retry and zero fixed backoff");
        }
        if x.retry_delays.iter().any(|d| !(0..=MAX_MILLIS).contains(d)) {
            return invalid("retry delay outside supported range");
        }
    }
    match x.kind.as_str() {
        "activity" | "signal" if x.name.is_empty() => return invalid("step name required"),
        "activity" | "signal" | "timer" | "switch" | "child" | "parallel" => {}
        other => return invalid(format!("unknown kind {other:?}")),
    }
    if !(0..=MAX_MILLIS).contains(&x.millis) || !(0..=MAX_MILLIS).contains(&x.backoff_millis) || x.attempts < 0 {
        return invalid("invalid timer or retry policy");
    }
    Ok(())
}

/// The `spec` column: the bytes Go's encoder writes for the same steps.
fn encode(steps: &[Step]) -> String {
    let mut out = String::new();
    gojson::list(&mut out, '[', ']', steps, encode_step);
    out
}

enum Value<'a> {
    Text(&'a str),
    Number(i64),
    Numbers(&'a [i64]),
    Map(&'a BTreeMap<String, String>),
    Children(&'a [Child]),
}

fn encode_object(out: &mut String, fields: Vec<(&str, Value)>) {
    gojson::list(out, '{', '}', fields, |out, (key, value)| {
        gojson::string(out, key);
        out.push(':');
        match value {
            Value::Text(s) => gojson::string(out, s),
            Value::Number(n) => out.push_str(&n.to_string()),
            Value::Numbers(all) => gojson::list(out, '[', ']', all, |out, n| out.push_str(&n.to_string())),
            Value::Map(map) => gojson::list(out, '{', '}', map, |out, (k, v)| {
                gojson::string(out, k);
                out.push(':');
                gojson::string(out, v);
            }),
            Value::Children(all) => gojson::list(out, '[', ']', all, |out, c| {
                let mut fields = vec![("name", Value::Text(&c.name)), ("version", Value::Number(c.version))];
                if !c.queue.is_empty() {
                    fields.push(("queue", Value::Text(&c.queue)));
                }
                encode_object(out, fields);
            }),
        }
    });
}

fn encode_step(out: &mut String, x: &Step) {
    let mut fields = Vec::new();
    if !x.retry_delays.is_empty() {
        fields.push(("retry_delays_ms", Value::Numbers(&x.retry_delays)));
    }
    for (key, value) in [("label", &x.label), ("next", &x.next), ("field", &x.field)] {
        if !value.is_empty() {
            fields.push((key, Value::Text(value)));
        }
    }
    if !x.cases.is_empty() {
        fields.push(("cases", Value::Map(&x.cases)));
    }
    if !x.default.is_empty() {
        fields.push(("default", Value::Text(&x.default)));
    }
    if !x.children.is_empty() {
        fields.push(("children", Value::Children(&x.children)));
    }
    fields.push(("kind", Value::Text(&x.kind)));
    if !x.name.is_empty() {
        fields.push(("name", Value::Text(&x.name)));
    }
    for (key, value) in [
        ("millis", x.millis),
        ("attempts", x.attempts),
        ("backoff_ms", x.backoff_millis),
    ] {
        if value != 0 {
            fields.push((key, Value::Number(value)));
        }
    }
    encode_object(out, fields);
}

impl Store {
    /// Records an immutable definition. The same one again is accepted.
    pub fn register(&self, name: &str, version: i64, steps: &[Step]) -> Result<(), Error> {
        if name.is_empty() || version < 1 || steps.is_empty() {
            return invalid("name, positive version and steps required");
        }
        validate_graph(steps)?;
        steps.iter().try_for_each(validate_step)?;
        let spec = encode(steps);
        self.transaction(|| {
            let found = self.query(
                "SELECT spec FROM definitions WHERE name=? AND version=?",
                params![name, version],
            )?;
            if let Some(row) = found.first() {
                return if row[0] == spec.as_bytes() {
                    Ok(())
                } else {
                    Err(Error::VersionConflict)
                };
            }
            for child in steps.iter().flat_map(|step| &step.children) {
                let sql = "SELECT 1 FROM definitions WHERE name=? AND version=?";
                if self.query(sql, params![child.name, child.version])?.is_empty() {
                    let message = format!("register child {} version {} first", child.name, child.version);
                    return Err(Error::UnknownDefinition(message));
                }
            }
            self.query("INSERT INTO definitions VALUES(?,?,?)", params![name, version, spec])?;
            Ok(())
        })
    }
}
