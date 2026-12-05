use std::collections::BTreeMap;

use rusqlite::{params, params_from_iter};

use crate::store::{number, text, Row};
use crate::{Error, Store};

const RUNNABLE: &str = "state IN ('ready','timer','leased','pending','join_ready')";

#[derive(Debug)]
pub struct Event {
    pub sequence: i64,
    pub time_millis: i64,
    pub kind: String,
    pub step: i64,
    pub data: Vec<u8>,
}

#[derive(Debug)]
pub struct Description {
    pub id: String,
    pub name: String,
    pub queue: String,
    pub state: String,
    pub version: i64,
    pub step: i64,
    pub attempt: i64,
    pub due_millis: i64,
    pub value: Vec<u8>,
    pub attributes: BTreeMap<String, String>,
}

fn page(limit: i64) -> Result<(), Error> {
    if (1..=1000).contains(&limit) {
        Ok(())
    } else {
        Err(Error::Invalid("limit must be 1..1000".into()))
    }
}

fn first_column(rows: Vec<Row>) -> Vec<String> {
    rows.iter().map(|row| text(&row[0])).collect()
}

impl Store {
    /// Events of a run after the exclusive sequence cursor, in order.
    pub fn history(&self, id: &str, after: i64, limit: i64) -> Result<Vec<Event>, Error> {
        page(limit)?;
        let sql = "SELECT seq,at,kind,step,data FROM events WHERE run=? AND seq>? ORDER BY seq LIMIT ?";
        let rows = self.query(sql, params![id, after, limit])?;
        Ok(rows
            .into_iter()
            .map(|v| Event {
                sequence: number(&v[0]),
                time_millis: number(&v[1]),
                kind: text(&v[2]),
                step: number(&v[3]),
                data: v[4].clone(),
            })
            .collect())
    }

    pub fn describe(&self, id: &str) -> Result<Description, Error> {
        let sql = "SELECT id,name,queue,state,version,step,attempt,due,value,k,v FROM runs LEFT JOIN attrs ON run=id WHERE id=? ORDER BY k";
        let rows = self.query(sql, [id])?;
        let v = rows.first().ok_or(Error::Missing)?;
        Ok(Description {
            id: text(&v[0]),
            name: text(&v[1]),
            queue: text(&v[2]),
            state: text(&v[3]),
            version: number(&v[4]),
            step: number(&v[5]),
            attempt: number(&v[6]),
            due_millis: number(&v[7]),
            value: v[8].clone(),
            attributes: rows
                .iter()
                .filter(|r| !r[9].is_empty())
                .map(|r| (text(&r[9]), text(&r[10])))
                .collect(),
        })
    }

    /// Run IDs in ID order. An empty state includes all runs.
    pub fn list(&self, state: &str, after: &str, limit: i64) -> Result<Vec<String>, Error> {
        page(limit)?;
        let rows = if state.is_empty() {
            self.query(
                "SELECT id FROM runs WHERE id>? ORDER BY id LIMIT ?",
                params![after, limit],
            )?
        } else {
            let sql = "SELECT id FROM runs WHERE state=? AND id>? ORDER BY id LIMIT ?";
            self.query(sql, params![state, after, limit])?
        };
        Ok(first_column(rows))
    }

    /// Runs with an exact attribute, filtered by state (unless empty) before the limit.
    pub fn find_in_state(
        &self,
        key: &str,
        value: &str,
        state: &str,
        after: &str,
        limit: i64,
    ) -> Result<Vec<String>, Error> {
        page(limit)?;
        let mut sql = String::from("SELECT run FROM attrs WHERE k=? AND v=? AND run>?");
        let limit = limit.to_string();
        let mut args = vec![key, value, after];
        if !state.is_empty() {
            sql.push_str(" AND EXISTS (SELECT 1 FROM runs WHERE id=attrs.run AND state=?)");
            args.push(state);
        }
        sql.push_str(" ORDER BY run LIMIT ?");
        args.push(&limit);
        Ok(first_column(self.query(&sql, params_from_iter(args))?))
    }

    /// The earliest time, in Unix milliseconds, at which this queue has a transition to make.
    pub fn next_due(&self, queue: &str) -> Result<Option<i64>, Error> {
        let sql = format!("SELECT due FROM runs WHERE queue=? AND {RUNNABLE} ORDER BY due,id LIMIT 1");
        Ok(self.query(&sql, [queue])?.first().map(|row| number(&row[0])))
    }
}
