//! The SQLite schema. Append a migration to change it; never edit one that has shipped.

use anyhow::{Result, ensure};
use rusqlite::{
    Connection, OpenFlags,
    functions::{Aggregate, Context, FunctionFlags},
};
use std::path::Path;

const MIGRATIONS: &[&str] = &[
    "
-- Times are nanoseconds in logs, as in OTLP, and seconds everywhere else.

-- Who sent logs: one run of an app, with everything it says about itself.
CREATE TABLE resources (
  id INTEGER PRIMARY KEY,
  attrs TEXT NOT NULL UNIQUE,
  app TEXT NOT NULL,
  service TEXT NOT NULL,
  seen INTEGER NOT NULL
);

CREATE TABLE containers (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  app TEXT NOT NULL,
  service TEXT NOT NULL,
  image TEXT NOT NULL,
  first_seen INTEGER NOT NULL,
  last_seen INTEGER NOT NULL
);

CREATE TABLE logs (
  id INTEGER PRIMARY KEY,
  ts INTEGER NOT NULL,
  severity INTEGER NOT NULL,
  app TEXT NOT NULL,
  service TEXT NOT NULL,
  resource INTEGER NOT NULL,
  body TEXT NOT NULL,
  attrs TEXT NOT NULL,          -- JSON, or '' for none
  trace_id TEXT NOT NULL,
  span_id TEXT NOT NULL
);
-- Both cover the volume chart, so it never reads the rows themselves.
CREATE INDEX logs_ts ON logs (ts, severity, app);
CREATE INDEX logs_app ON logs (app, ts, severity);
CREATE INDEX logs_trace ON logs (trace_id) WHERE trace_id != '';

CREATE VIRTUAL TABLE logs_text USING fts5 (body, attrs, content = 'logs', content_rowid = 'id');
CREATE TRIGGER logs_insert AFTER INSERT ON logs BEGIN
  INSERT INTO logs_text (rowid, body, attrs) VALUES (new.id, new.body, new.attrs);
END;
CREATE TRIGGER logs_delete AFTER DELETE ON logs BEGIN
  INSERT INTO logs_text (logs_text, rowid, body, attrs) VALUES ('delete', old.id, old.body, old.attrs);
END;

CREATE TABLE series (
  id INTEGER PRIMARY KEY,
  app TEXT NOT NULL,            -- 'host' for the server itself
  service TEXT NOT NULL,
  name TEXT NOT NULL,
  unit TEXT NOT NULL,
  kind TEXT NOT NULL,           -- gauge, counter or histogram
  attrs TEXT NOT NULL,
  bounds TEXT NOT NULL,         -- histogram bucket bounds, JSON
  last TEXT,                    -- last running total of a counter, JSON
  UNIQUE (name, app, service, attrs, kind)
);
-- Every level has the same columns. Counters and histograms hold the increase, not the total.
CREATE TABLE points (
  series INTEGER NOT NULL, ts INTEGER NOT NULL, count REAL NOT NULL, sum REAL NOT NULL,
  min REAL, max REAL, buckets TEXT, PRIMARY KEY (series, ts)
) WITHOUT ROWID;
CREATE TABLE points_5m (
  series INTEGER NOT NULL, ts INTEGER NOT NULL, count REAL NOT NULL, sum REAL NOT NULL,
  min REAL, max REAL, buckets TEXT, PRIMARY KEY (series, ts)
) WITHOUT ROWID;
CREATE TABLE points_1h (
  series INTEGER NOT NULL, ts INTEGER NOT NULL, count REAL NOT NULL, sum REAL NOT NULL,
  min REAL, max REAL, buckets TEXT, PRIMARY KEY (series, ts)
) WITHOUT ROWID;
-- Windows with new points that the coarser levels don't have yet.
CREATE TABLE dirty (step INTEGER NOT NULL, ts INTEGER NOT NULL, PRIMARY KEY (step, ts)) WITHOUT ROWID;

-- The latest result of each health check; its history is in the metrics check.*.
CREATE TABLE checks (
  url TEXT PRIMARY KEY,
  app TEXT NOT NULL,
  ts INTEGER NOT NULL,
  up INTEGER NOT NULL,
  since INTEGER NOT NULL,       -- when `up` last changed
  status INTEGER,
  error TEXT NOT NULL,
  ms REAL,
  cert_seconds REAL
);

CREATE TABLE alerts (
  id INTEGER PRIMARY KEY,
  key TEXT NOT NULL,
  app TEXT NOT NULL,
  severity TEXT NOT NULL,       -- warning or critical
  title TEXT NOT NULL,
  detail TEXT NOT NULL,
  started INTEGER NOT NULL,
  resolved INTEGER
);
CREATE UNIQUE INDEX alerts_active ON alerts (key) WHERE resolved IS NULL;
CREATE INDEX alerts_started ON alerts (started);
",
    "
CREATE TABLE spans (
  id INTEGER PRIMARY KEY,
  trace_id TEXT NOT NULL,
  span_id TEXT NOT NULL,
  parent_id TEXT NOT NULL,      -- '' at the top of a trace
  app TEXT NOT NULL,
  service TEXT NOT NULL,
  resource INTEGER NOT NULL,
  name TEXT NOT NULL,
  kind INTEGER NOT NULL,        -- as in OTLP: 2 server, 3 client, 4 producer, 5 consumer
  start INTEGER NOT NULL,       -- nanoseconds
  duration INTEGER NOT NULL,    -- nanoseconds
  error INTEGER NOT NULL,
  message TEXT NOT NULL,
  attrs TEXT NOT NULL,
  events TEXT NOT NULL,         -- JSON: [{ts, name, attrs}], or ''
  entry INTEGER NOT NULL,       -- where a request enters a service; what lists show
  UNIQUE (trace_id, span_id)
);
CREATE INDEX spans_start ON spans (start);
CREATE INDEX spans_entry ON spans (start) WHERE entry;
CREATE INDEX spans_entry_app ON spans (app, start) WHERE entry;
",
];

/// Adds up histogram buckets, stored as JSON arrays. Rows with other bounds are left out.
struct AddBuckets;

impl Aggregate<Vec<f64>, Option<String>> for AddBuckets {
    fn init(&self, _: &mut Context<'_>) -> rusqlite::Result<Vec<f64>> {
        Ok(Vec::new())
    }
    fn step(&self, ctx: &mut Context<'_>, acc: &mut Vec<f64>) -> rusqlite::Result<()> {
        let Some(text) = ctx.get::<Option<String>>(0)? else { return Ok(()) };
        let buckets: Vec<f64> = serde_json::from_str(&text).unwrap_or_default();
        if acc.is_empty() {
            *acc = buckets;
        } else if acc.len() == buckets.len() {
            acc.iter_mut().zip(buckets).for_each(|(a, b)| *a += b);
        }
        Ok(())
    }
    fn finalize(&self, _: &mut Context<'_>, acc: Option<Vec<f64>>) -> rusqlite::Result<Option<String>> {
        Ok(acc.filter(|b| !b.is_empty()).map(|b| serde_json::to_string(&b).unwrap_or_default()))
    }
}

fn prepare(db: &Connection) -> Result<()> {
    db.busy_timeout(std::time::Duration::from_secs(10))?;
    db.set_prepared_statement_cache_capacity(64);
    db.create_aggregate_function("add_buckets", 1, FunctionFlags::SQLITE_DETERMINISTIC, AddBuckets)?;
    Ok(())
}

/// The one connection that writes.
pub fn open(path: &Path) -> Result<Connection> {
    let mut db = Connection::open(path)?;
    prepare(&db)?;
    // Before the first table, or it has no effect.
    db.pragma_update(None, "auto_vacuum", "INCREMENTAL")?;
    db.pragma_update(None, "journal_mode", "WAL")?;
    db.pragma_update(None, "synchronous", "NORMAL")?;
    db.pragma_update(None, "cache_size", -16_000)?;
    db.pragma_update(None, "journal_size_limit", 64 << 20)?;
    let version: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
    let version = version as usize;
    ensure!(version <= MIGRATIONS.len(), "the database is from a newer version ({version})");
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(version) {
        let tx = db.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", i as i64 + 1)?;
        tx.commit()?;
    }
    Ok(db)
}

pub fn open_read(path: &Path) -> Result<Connection> {
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    prepare(&db)?;
    db.pragma_update(None, "query_only", true)?;
    db.pragma_update(None, "cache_size", -8_000)?;
    Ok(db)
}
