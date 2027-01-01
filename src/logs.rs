//! Searching logs.

use anyhow::{Context, Result};
use rusqlite::{Connection, Row, params_from_iter, types::Value as Sql};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

const NS: i64 = 1_000_000_000;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Filter {
    /// `a,b` for several.
    pub app: Option<String>,
    pub service: Option<String>,
    /// Lowest severity: debug, info, warn or error.
    pub level: Option<String>,
    /// Words (each can be the start of one), "exact phrases", -not and field=value.
    pub q: Option<String>,
    /// Seconds since 1970.
    pub from: Option<i64>,
    pub to: Option<i64>,
    pub trace: Option<String>,
    /// From a previous page: entries older than this one.
    pub before: Option<String>,
    /// For following: entries that arrived after this id, oldest first.
    pub after: Option<i64>,
    pub limit: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct Entry {
    /// A string: nanoseconds don't fit into JavaScript's numbers.
    pub ts: String,
    pub id: i64,
    pub severity: i64,
    pub app: String,
    pub service: String,
    pub body: String,
    pub attrs: Value,
    pub trace: String,
    pub span: String,
}

pub const COLUMNS: &str = "ts, id, severity, app, service, body, attrs, trace_id, span_id";

pub fn entry(r: &Row) -> rusqlite::Result<Entry> {
    let attrs: String = r.get(6)?;
    Ok(Entry {
        ts: r.get::<_, i64>(0)?.to_string(),
        id: r.get(1)?,
        severity: r.get(2)?,
        app: r.get(3)?,
        service: r.get(4)?,
        body: r.get(5)?,
        attrs: serde_json::from_str(&attrs).unwrap_or(Value::Object(Map::new())),
        trace: r.get(7)?,
        span: r.get(8)?,
    })
}

pub fn severity_from(level: &str) -> i64 {
    match level {
        "debug" => 5,
        "info" => 9,
        "warn" => 13,
        "error" => 17,
        _ => 0,
    }
}

/// Splits on spaces outside quotes. The flag says whether the word was quoted.
fn words(q: &str) -> Vec<(String, bool)> {
    let (mut out, mut word, mut quoted, mut inside) = (Vec::new(), String::new(), false, false);
    for c in q.chars() {
        match c {
            '"' => {
                quoted = true;
                inside = !inside;
            }
            c if c.is_whitespace() && !inside => {
                if !word.is_empty() {
                    out.push((std::mem::take(&mut word), quoted));
                }
                quoted = false;
            }
            c => word.push(c),
        }
    }
    if !word.is_empty() {
        out.push((word, quoted));
    }
    out
}

/// The WHERE clause and its parameters. An `in_text` index is only used when there are words.
fn conditions(f: &Filter) -> (String, Vec<Sql>) {
    let (mut sql, mut args) = (vec!["1".to_owned()], Vec::<Sql>::new());
    if let Some(apps) = f.app.as_deref().filter(|a| !a.is_empty()) {
        let apps: Vec<_> = apps.split(',').collect();
        sql.push(format!("app IN ({})", vec!["?"; apps.len()].join(",")));
        args.extend(apps.into_iter().map(|a| a.to_owned().into()));
    }
    if let Some(s) = f.service.as_deref().filter(|s| !s.is_empty()) {
        sql.push("service = ?".into());
        args.push(s.to_owned().into());
    }
    if let Some(n) = f.level.as_deref().map(severity_from).filter(|n| *n > 0) {
        sql.push("severity >= ?".into());
        args.push(n.into());
    }
    if let Some(t) = f.from {
        sql.push("ts >= ?".into());
        args.push(t.saturating_mul(NS).into());
    }
    if let Some(t) = f.to {
        sql.push("ts < ?".into());
        args.push(t.saturating_mul(NS).into());
    }
    if let Some(t) = f.trace.as_deref().filter(|t| !t.is_empty()) {
        sql.push("trace_id = ?".into());
        args.push(t.to_owned().into());
    }
    let mut wanted = Vec::new();
    for (word, quoted) in words(f.q.as_deref().unwrap_or("")) {
        if !quoted
            && let Some((key, v)) = word.split_once('=')
            && !key.is_empty()
            && !key.contains('"')
        {
            sql.push("attrs != '' AND CAST(json_extract(attrs, ?) AS TEXT) = ?".into());
            args.push(format!("$.\"{key}\"").into());
            args.push(v.to_owned().into());
            continue;
        }
        let (not, word) = match word.strip_prefix('-') {
            Some(w) if !w.is_empty() => (true, w),
            _ => (false, word.as_str()),
        };
        // Only punctuation: the index has nothing for it.
        if !word.chars().any(char::is_alphanumeric) {
            continue;
        }
        let term = format!("\"{}\"{}", word.replace('"', "\"\""), if quoted { "" } else { "*" });
        if not {
            sql.push("id NOT IN (SELECT rowid FROM logs_text WHERE logs_text MATCH ?)".into());
            args.push(term.into());
        } else {
            wanted.push(term);
        }
    }
    if !wanted.is_empty() {
        sql.push("id IN (SELECT rowid FROM logs_text WHERE logs_text MATCH ?)".into());
        args.push(wanted.join(" AND ").into());
    }
    (sql.join(" AND "), args)
}

/// Newest first; or what is new since `after`, oldest first.
pub fn entries(db: &Connection, f: &Filter) -> Result<Vec<Entry>> {
    let (mut sql, mut args) = conditions(f);
    let limit = f.limit.unwrap_or(200).clamp(1, 1000);
    let mut order = "ts DESC, id DESC";
    if let Some(id) = f.after {
        sql += " AND id > ?";
        args.push(id.into());
        order = "id";
    } else if let Some(cursor) = &f.before {
        let (ts, id) = cursor.split_once(':').context("before is not a cursor")?;
        sql += " AND (ts, id) < (?, ?)";
        args.push(ts.parse::<i64>()?.into());
        args.push(id.parse::<i64>()?.into());
    }
    args.push(limit.into());
    Ok(db
        .prepare(&format!("SELECT {COLUMNS} FROM logs WHERE {sql} ORDER BY {order} LIMIT ?"))?
        .query_map(params_from_iter(args), entry)?
        .collect::<Result<_, _>>()?)
}

/// A page of entries with the cursor for the next one.
pub fn search(db: &Connection, f: &Filter) -> Result<Value> {
    let limit = f.limit.unwrap_or(200).clamp(1, 1000);
    let entries = entries(db, f)?;
    let next = entries.last().filter(|_| entries.len() as i64 == limit).map(|e| format!("{}:{}", e.ts, e.id));
    let newest: i64 = db.query_row("SELECT coalesce(max(id), 0) FROM logs", [], |r| r.get(0))?;
    Ok(json!({ "entries": entries, "next": next, "newest": newest }))
}

/// Entries per time step: [time, debug, info, warn, error].
pub fn volume(db: &Connection, f: &Filter, now: i64) -> Result<Value> {
    let to = f.to.unwrap_or(now);
    let from = f.from.unwrap_or(to - 86_400).min(to - 1);
    let step = crate::metrics::nice_step((to - from) / 90);
    let filter = Filter { from: Some(from), to: Some(to), ..f.clone() };
    let (sql, args) = conditions(&filter);
    let mut stmt = db.prepare(&format!(
        "SELECT ts / {n} * {step} AS t, sum(severity < 9), sum(severity BETWEEN 9 AND 12), sum(severity BETWEEN 13 AND 16), sum(severity >= 17)
         FROM logs WHERE {sql} GROUP BY t ORDER BY t",
        n = step * NS
    ))?;
    let rows: Vec<[i64; 5]> = stmt
        .query_map(params_from_iter(args), |r| Ok([r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?]))?
        .collect::<Result<_, _>>()?;
    Ok(json!({ "from": from, "to": to, "step": step, "rows": rows }))
}

#[derive(Serialize)]
pub struct Problem {
    pub count: i64,
    pub last: Entry,
}

/// Recent warnings and errors, with repeats of the same message put together.
pub fn problems(db: &Connection, app: &str, from: i64) -> Result<Vec<Problem>> {
    let rows: Vec<Entry> = db
        .prepare_cached(&format!("SELECT {COLUMNS} FROM logs WHERE app = ? AND ts >= ? AND severity >= 13 ORDER BY ts DESC LIMIT 2000"))?
        .query_map((app, from * NS), entry)?
        .collect::<Result<_, _>>()?;
    let mut out: Vec<(String, Problem)> = Vec::new();
    for e in rows {
        let key = format!("{}{}", e.service, pattern(&e.body));
        if let Some((_, p)) = out.iter_mut().find(|(k, _)| *k == key) {
            p.count += 1;
        } else if out.len() < 20 {
            out.push((key, Problem { count: 1, last: e }));
        }
    }
    out.sort_by_key(|(_, p)| -p.last.severity);
    Ok(out.into_iter().map(|(_, p)| p).collect())
}

/// The first line without what differs between repeats: numbers, ids, quoted values.
fn pattern(body: &str) -> String {
    let mut out = String::new();
    for word in body.lines().next().unwrap_or("").split_whitespace().take(30) {
        out.push_str(if word.chars().any(|c| c.is_ascii_digit()) { "#" } else { word });
        out.push(' ');
    }
    out
}
