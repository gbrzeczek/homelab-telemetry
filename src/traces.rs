//! Finding and showing traces.

use std::collections::HashMap;

use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, params_from_iter, types::Value as Sql};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::logs;

const NS: i64 = 1_000_000_000;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Filter {
    pub app: Option<String>,
    /// Parts of the name, and attribute=value.
    pub q: Option<String>,
    /// The exact name of the operation, such as `GET /api/orders`.
    pub name: Option<String>,
    pub min_ms: Option<f64>,
    /// Only failed ones.
    pub errors: Option<bool>,
    /// Seconds since 1970.
    pub from: Option<i64>,
    pub to: Option<i64>,
    /// `recent` (default) or `slow`.
    pub sort: Option<String>,
    pub before: Option<String>,
    pub limit: Option<i64>,
}

/// Requests, newest or slowest first: every span where one enters a service.
pub fn search(db: &Connection, f: &Filter) -> Result<Value> {
    let (mut sql, mut args) = (vec!["entry".to_owned()], Vec::<Sql>::new());
    let mut add = |cond: &str, values: Vec<Sql>| {
        sql.push(cond.to_owned());
        args.extend(values);
    };
    if let Some(app) = f.app.as_ref().filter(|a| !a.is_empty()) {
        add("app = ?", vec![app.clone().into()]);
    }
    if let Some(name) = f.name.as_ref().filter(|n| !n.is_empty()) {
        add("name = ?", vec![name.clone().into()]);
    }
    for word in f.q.as_deref().unwrap_or("").split_whitespace() {
        match word.split_once('=') {
            Some((key, v)) if !key.is_empty() && !key.contains('"') => {
                add("CAST(json_extract(attrs, ?) AS TEXT) = ?", vec![format!("$.\"{key}\"").into(), v.to_owned().into()]);
            }
            _ => add("instr(lower(name), lower(?)) > 0", vec![word.to_owned().into()]),
        }
    }
    if let Some(ms) = f.min_ms {
        add("duration >= ?", vec![((ms * 1e6) as i64).into()]);
    }
    if f.errors == Some(true) {
        add("error", vec![]);
    }
    if let Some(t) = f.from {
        add("start >= ?", vec![t.saturating_mul(NS).into()]);
    }
    if let Some(t) = f.to {
        add("start < ?", vec![t.saturating_mul(NS).into()]);
    }
    let slow = f.sort.as_deref() == Some("slow");
    let order = if slow { "duration" } else { "start" };
    if let Some(cursor) = &f.before {
        let (value, id) = cursor.split_once(':').context("before is not a cursor")?;
        add(&format!("({order}, id) < (?, ?)"), vec![value.parse::<i64>()?.into(), id.parse::<i64>()?.into()]);
    }
    let limit = f.limit.unwrap_or(100).clamp(1, 500);
    args.push(limit.into());

    let mut next = None;
    let mut stmt = db.prepare(&format!(
        "SELECT trace_id, span_id, app, service, name, start, duration, error, CAST(coalesce(attrs ->> '$.\"http.response.status_code\"', attrs ->> '$.\"http.status_code\"') AS INTEGER), id,
           (SELECT count(*) FROM spans c WHERE c.trace_id = s.trace_id), (SELECT count(*) FROM spans c WHERE c.trace_id = s.trace_id AND c.error)
         FROM spans s WHERE {} ORDER BY {order} DESC, id DESC LIMIT ?",
        sql.join(" AND ")
    ))?;
    let rows = stmt
        .query_map(params_from_iter(args), |r| {
            let (start, duration, id): (i64, i64, i64) = (r.get(5)?, r.get(6)?, r.get(9)?);
            next = Some(format!("{}:{id}", if slow { duration } else { start }));
            Ok(json!({
                "trace": r.get::<_, String>(0)?, "span": r.get::<_, String>(1)?, "app": r.get::<_, String>(2)?, "service": r.get::<_, String>(3)?,
                "name": r.get::<_, String>(4)?, "start": start as f64 / 1e9, "ms": duration as f64 / 1e6, "error": r.get::<_, bool>(7)?,
                "status": r.get::<_, Option<i64>>(8)?, "spans": r.get::<_, i64>(10)?, "errors": r.get::<_, i64>(11)?,
            }))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let next = next.filter(|_| rows.len() as i64 == limit);
    Ok(json!({ "traces": rows, "next": next }))
}

/// Every span and log entry of one trace, in order of time.
pub fn one(db: &Connection, trace: &str) -> Result<Value> {
    let mut stmt = db.prepare_cached(
        "SELECT span_id, parent_id, s.app, s.service, name, kind, start, duration, error, message, s.attrs, events, r.attrs
         FROM spans s LEFT JOIN resources r ON r.id = s.resource WHERE trace_id = ? ORDER BY start, s.id LIMIT 5000",
    )?;
    let parse = |text: Option<String>, empty: Value| text.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(empty);
    let spans: Vec<Value> = stmt
        .query_map([trace], |r| {
            Ok(json!({
                "id": r.get::<_, String>(0)?, "parent": r.get::<_, String>(1)?, "app": r.get::<_, String>(2)?, "service": r.get::<_, String>(3)?,
                "name": r.get::<_, String>(4)?, "kind": r.get::<_, i64>(5)?, "start": r.get::<_, i64>(6)?.to_string(), "ms": r.get::<_, i64>(7)? as f64 / 1e6,
                "error": r.get::<_, bool>(8)?, "message": r.get::<_, String>(9)?, "attrs": parse(r.get(10)?, json!({})), "events": parse(r.get(11)?, json!([])),
                "resource": parse(r.get(12)?, json!({})),
            }))
        })?
        .collect::<Result<_, _>>()?;
    let entries: Vec<logs::Entry> = db
        .prepare_cached(&format!("SELECT {} FROM logs WHERE trace_id = ? AND trace_id != '' ORDER BY ts, id LIMIT 1000", logs::COLUMNS))?
        .query_map([trace], logs::entry)?
        .collect::<Result<_, _>>()?;
    ensure!(!spans.is_empty() || !entries.is_empty(), "This trace is not stored (any more).");
    Ok(json!({ "trace": trace, "spans": spans, "logs": entries }))
}

#[derive(Serialize)]
pub struct Operation {
    pub name: String,
    pub count: usize,
    pub errors: usize,
    pub p50: f64,
    pub p95: f64,
}

/// An app's requests by name, the most frequent first.
pub fn operations(db: &Connection, app: &str, from: i64) -> Result<Vec<Operation>> {
    let mut stmt = db
        .prepare_cached("SELECT name, duration, error FROM spans WHERE entry AND app = ? AND start >= ? ORDER BY start DESC LIMIT 50000")?;
    let mut rows = stmt.query((app, from * NS))?;
    let mut groups: HashMap<String, (Vec<i64>, usize)> = HashMap::new();
    while let Some(r) = rows.next()? {
        let g = groups.entry(r.get(0)?).or_default();
        g.0.push(r.get(1)?);
        g.1 += usize::from(r.get::<_, bool>(2)?);
    }
    let mut out: Vec<Operation> = groups
        .into_iter()
        .map(|(name, (mut d, errors))| {
            d.sort_unstable();
            let at = |q: f64| d[((d.len() - 1) as f64 * q).round() as usize] as f64 / 1e6;
            Operation { name, count: d.len(), errors, p50: at(0.5), p95: at(0.95) }
        })
        .collect();
    out.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
    out.truncate(30);
    Ok(out)
}

/// Requests and failed requests by app.
pub fn failures(db: &Connection, from: i64) -> Result<Vec<(String, i64, i64)>> {
    let mut stmt = db.prepare_cached("SELECT app, count(*), sum(error) FROM spans WHERE entry AND start >= ? GROUP BY app")?;
    Ok(stmt.query_map([from * NS], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>()?)
}
