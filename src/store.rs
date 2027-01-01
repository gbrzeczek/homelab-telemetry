//! Writes telemetry. One thread owns the writing connection; requests wait for the commit, so
//! the Collector only forgets what is safely stored.

use std::{
    collections::{BTreeMap, HashMap, HashSet, hash_map::Entry},
    sync::{Arc, mpsc},
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::Value;
use tokio::sync::oneshot;

use crate::{
    config::Config,
    otlp::{Attrs, Kind, Log, Metric, Point, Span, text},
};

pub const RAW_SECONDS: i64 = 3 * 86_400;
pub const FINE_SECONDS: i64 = 30 * 86_400;
/// A label with endless values (a path, a user id) must not fill the disk.
const MAX_SERIES: usize = 500;
const NS: i64 = 1_000_000_000;

pub fn now() -> i64 {
    now_ns() / NS
}

pub fn now_ns() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos() as i64
}

pub enum Batch {
    Logs(Vec<(Attrs, Vec<Log>)>),
    Metrics(Vec<(Attrs, Vec<Metric>)>),
    Spans(Vec<(Attrs, Vec<Span>)>),
}

type Job = Box<dyn FnOnce(&mut Writer) + Send>;

/// Sends work to the writer thread.
#[derive(Clone)]
pub struct Store(mpsc::SyncSender<Job>);

/// The queue is full; the sender should try again.
#[derive(Debug)]
pub struct Busy;

impl Store {
    pub fn start(cfg: Arc<Config>) -> Result<(Self, std::thread::JoinHandle<()>)> {
        let mut writer = Writer::open(cfg)?;
        let (tx, rx) = mpsc::sync_channel::<Job>(32);
        let thread = std::thread::Builder::new().name("writer".into()).spawn(move || {
            for job in rx {
                job(&mut writer);
            }
            // Every sender is gone: a normal shutdown.
            if let Err(e) = writer.save_totals() {
                eprintln!("error: save counters: {e:#}");
            }
        })?;
        Ok((Self(tx), thread))
    }

    pub async fn run<T: Send + 'static>(&self, f: impl FnOnce(&mut Writer) -> Result<T> + Send + 'static) -> Result<Result<T>, Busy> {
        let (tx, rx) = oneshot::channel();
        let job: Job = Box::new(move |w| {
            let result = f(w);
            if result.is_err() {
                // The transaction is gone, and with it rows that the caches may point to.
                w.forget();
            }
            let _ = tx.send(result);
        });
        self.0.try_send(job).map_err(|_| Busy)?;
        Ok(rx.await.unwrap_or_else(|_| Err(anyhow::anyhow!("the writer stopped"))))
    }

    pub async fn write(&self, batch: Batch) -> Result<Result<()>, Busy> {
        self.run(move |w| w.write(batch)).await
    }
}

/// Whose data it is.
#[derive(Clone, Debug, PartialEq)]
struct Owner {
    app: String,
    service: String,
}

struct Source {
    id: i64,
    owner: Owner,
    seen: i64,
}

struct Series {
    id: i64,
    bounds: Vec<f64>,
    /// The running total that the next point is compared with.
    last: Option<Point>,
    changed: bool,
}

/// A check's result, put together from the Collector's separate metrics about one URL.
#[derive(Default)]
struct Check {
    ts: i64,
    up: bool,
    status: Option<i64>,
    error: String,
    ms: Option<f64>,
    cert: Option<f64>,
}

pub struct Writer {
    pub db: Connection,
    pub cfg: Arc<Config>,
    cache: Cache,
}

/// What the writer knows by heart. Cleared when a transaction fails.
#[derive(Default)]
struct Cache {
    sources: HashMap<String, Source>,
    /// CPU time and its moment (ns), by container id.
    cpu: HashMap<String, (i64, f64)>,
    series: HashMap<(String, String, String, String, &'static str), Series>,
    /// Series per metric and app.
    counts: HashMap<(String, String), usize>,
    full: HashSet<(String, String)>,
}

fn kind_name(kind: &Kind) -> &'static str {
    match kind {
        Kind::Gauge => "gauge",
        Kind::Counter => "counter",
        Kind::Histogram => "histogram",
    }
}

fn json<T: serde::Serialize>(v: &T) -> String {
    serde_json::to_string(v).unwrap_or_default()
}

impl Writer {
    pub fn open(cfg: Arc<Config>) -> Result<Self> {
        let db = crate::schema::open(&cfg.db).with_context(|| format!("open {}", cfg.db.display()))?;
        Ok(Self { db, cfg, cache: Cache::default() })
    }

    fn forget(&mut self) {
        self.cache = Cache::default();
    }

    pub fn write(&mut self, batch: Batch) -> Result<()> {
        let tx = self.db.transaction()?;
        match batch {
            Batch::Logs(list) => self.cache.logs(&tx, &self.cfg, list)?,
            Batch::Metrics(list) => self.cache.metrics(&tx, &self.cfg, list)?,
            Batch::Spans(list) => self.cache.spans(&tx, &self.cfg, list)?,
        }
        tx.commit()?;
        Ok(())
    }

    // --- housekeeping --------------------------------------------------------------------

    pub fn save_totals(&mut self) -> Result<()> {
        let tx = self.db.transaction()?;
        for s in self.cache.series.values_mut().filter(|s| s.changed) {
            if let Some(l) = &s.last {
                tx.prepare_cached("UPDATE series SET last = ? WHERE id = ?")?
                    .execute(params![json(&(l.ts, l.count, l.sum, &l.buckets)), s.id])?;
            }
            s.changed = false;
        }
        tx.commit()?;
        Ok(())
    }

    /// Fills the 5-minute and 1-hour levels from finished windows.
    pub fn roll_up(&mut self, now: i64) -> Result<()> {
        for (step, from, to, next) in [(300, "points", "points_5m", Some(3600)), (3600, "points_5m", "points_1h", None)] {
            let tx = self.db.transaction()?;
            let windows: Vec<i64> = tx
                .prepare("SELECT ts FROM dirty WHERE step = ? AND ts + step <= ?")?
                .query_map(params![step, now - 20], |r| r.get(0))?
                .collect::<Result<_, _>>()?;
            for ts in windows {
                tx.prepare_cached(&format!(
                    "INSERT OR REPLACE INTO {to}
                     SELECT s.id, ?1, sum(p.count), sum(p.sum), min(coalesce(p.min, p.sum / p.count)), max(coalesce(p.max, p.sum / p.count)), add_buckets(p.buckets)
                     FROM series s CROSS JOIN {from} p ON p.series = s.id AND p.ts >= ?1 AND p.ts < ?1 + ?2 GROUP BY s.id"
                ))?
                .execute(params![ts, step])?;
                tx.execute("DELETE FROM dirty WHERE step = ? AND ts = ?", params![step, ts])?;
                if let Some(next) = next {
                    tx.execute("INSERT OR IGNORE INTO dirty VALUES (?, ?)", params![next, ts / next * next])?;
                }
            }
            tx.commit()?;
        }
        Ok(())
    }

    /// Deletes what is too old, a little at a time so that new data never waits long.
    /// Returns whether there is more to do.
    pub fn clean_up(&mut self, now: i64) -> Result<bool> {
        const STEP: i64 = 5_000;
        let mut more = self.delete_oldest("logs", "ts", (now - self.cfg.logs_days * 86_400) * NS, STEP)? == STEP as usize;
        more |= self.delete_oldest("spans", "start", (now - self.cfg.traces_days * 86_400) * NS, STEP)? == STEP as usize;

        let tx = self.db.transaction()?;
        for (table, keep) in [("points", RAW_SECONDS), ("points_5m", FINE_SECONDS), ("points_1h", self.cfg.metrics_days * 86_400)] {
            tx.execute(&format!("DELETE FROM {table} WHERE (series, ts) IN (SELECT s.id, p.ts FROM series s CROSS JOIN {table} p ON p.series = s.id AND p.ts < ?)"), [now - keep])?;
        }
        tx.execute("DELETE FROM resources WHERE seen < ?", [now - self.cfg.logs_days * 86_400])?;
        tx.execute("DELETE FROM containers WHERE last_seen < ?", [now - self.cfg.logs_days * 86_400])?;
        tx.execute("DELETE FROM alerts WHERE resolved < ?", [now - self.cfg.metrics_days * 86_400])?;
        // A check that was taken off the list.
        tx.execute("DELETE FROM checks WHERE ts < ?", [now - 86_400])?;
        tx.commit()?;

        if self.size()? > self.cfg.max_bytes {
            // Logs and traces are by far the largest. The same share of both goes, oldest first.
            more |= self.delete_oldest("logs", "ts", i64::MAX, STEP)? + self.delete_oldest("spans", "start", i64::MAX, STEP)? > 0;
        }
        self.db.execute_batch("PRAGMA incremental_vacuum(2000)")?;
        Ok(more)
    }

    fn delete_oldest(&mut self, table: &str, time: &str, before: i64, limit: i64) -> Result<usize> {
        let sql = format!("DELETE FROM {table} WHERE id IN (SELECT id FROM {table} WHERE {time} < ? ORDER BY {time} LIMIT ?)");
        Ok(self.db.execute(&sql, [before, limit])?)
    }

    /// Bytes in use, without pages that are free again.
    fn size(&self) -> Result<i64> {
        Ok(self.db.query_row(
            "SELECT (page_count - freelist_count) * page_size FROM pragma_page_count, pragma_freelist_count, pragma_page_size",
            [],
            |r| r.get(0),
        )?)
    }
}

impl Cache {
    // --- who sent it ---------------------------------------------------------------------

    /// Remembers a container that the Collector reports. None for one to ignore.
    fn container(tx: &Transaction, cfg: &Config, attrs: &Attrs, ts: i64) -> Result<Option<Owner>> {
        let name = text(attrs, "container.name").trim_start_matches('/');
        if cfg.ignores_container(name) {
            return Ok(None);
        }
        let project = text(attrs, "container.label.com.docker.compose.project");
        let service = text(attrs, "container.label.com.docker.compose.service");
        let owner = Owner {
            app: cfg.app_of_project(if project.is_empty() { name } else { project }),
            service: if service.is_empty() { name } else { service }.to_owned(),
        };
        tx.prepare_cached(
            "INSERT INTO containers VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)
             ON CONFLICT (id) DO UPDATE SET name = ?2, app = ?3, service = ?4, last_seen = max(last_seen, ?6)",
        )?
        .execute(params![text(attrs, "container.id"), name, owner.app, owner.service, text(attrs, "container.image.name"), ts])?;
        Ok(Some(owner))
    }

    /// The app that sent something. Only the Collector's host metrics have no service name.
    fn owner(cfg: &Config, attrs: &Attrs, unnamed: &str) -> Owner {
        match text(attrs, "service.name") {
            "" => Owner { app: unnamed.to_owned(), service: String::new() },
            service => Owner { app: cfg.app_of_service(service), service: service.to_owned() },
        }
    }

    /// The stored id of a resource and its owner.
    fn source(&mut self, tx: &Transaction, cfg: &Config, attrs: &Attrs) -> Result<(i64, Owner)> {
        let key = json(attrs);
        let now = now();
        if let Some(s) = self.sources.get_mut(&key) {
            if now - s.seen > 3600 {
                s.seen = now;
                tx.execute("UPDATE resources SET seen = ? WHERE id = ?", params![now, s.id])?;
            }
            return Ok((s.id, s.owner.clone()));
        }
        let owner = Self::owner(cfg, attrs, "unknown");
        let id = tx
            .prepare_cached(
                "INSERT INTO resources (attrs, app, service, seen) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (attrs) DO UPDATE SET app = ?2, service = ?3, seen = ?4 RETURNING id",
            )?
            .query_row(params![key, owner.app, owner.service, now], |r| r.get(0))?;
        if self.sources.len() > 5_000 {
            self.sources.clear();
        }
        self.sources.insert(key, Source { id, owner: owner.clone(), seen: now });
        Ok((id, owner))
    }

    // --- logs ----------------------------------------------------------------------------

    fn logs(&mut self, tx: &Transaction, cfg: &Config, list: Vec<(Attrs, Vec<Log>)>) -> Result<()> {
        let oldest = (now() - cfg.logs_days * 86_400) * NS;
        for (attrs, logs) in list {
            let (resource, owner) = self.source(tx, cfg, &attrs)?;
            let mut insert = tx.prepare_cached(
                "INSERT INTO logs (ts, severity, app, service, resource, body, attrs, trace_id, span_id)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )?;
            for log in logs {
                if log.ts < oldest || log.body.is_empty() {
                    continue;
                }
                let attrs = if log.attrs.is_empty() { String::new() } else { json(&log.attrs) };
                insert.execute(params![
                    log.ts,
                    log.severity,
                    owner.app,
                    owner.service,
                    resource,
                    log.body,
                    attrs,
                    log.trace_id,
                    log.span_id
                ])?;
            }
        }
        Ok(())
    }

    // --- traces --------------------------------------------------------------------------

    fn spans(&mut self, tx: &Transaction, cfg: &Config, list: Vec<(Attrs, Vec<Span>)>) -> Result<()> {
        const SERVER: i32 = 2;
        const CONSUMER: i32 = 5;
        let oldest = (now() - cfg.traces_days * 86_400) * NS;
        for (attrs, spans) in list {
            let (resource, owner) = self.source(tx, cfg, &attrs)?;
            // A repeated delivery changes nothing.
            let mut insert = tx.prepare_cached(
                "INSERT OR IGNORE INTO spans (trace_id, span_id, parent_id, app, service, resource, name, kind, start, duration, error, message, attrs, events, entry)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )?;
            for s in spans {
                if s.trace_id.is_empty() || s.span_id.is_empty() || s.start < oldest {
                    continue;
                }
                let entry = s.parent_id.is_empty() || matches!(s.kind, SERVER | CONSUMER);
                let events = if s.events.is_empty() { String::new() } else { json(&s.events) };
                insert.execute(params![
                    s.trace_id,
                    s.span_id,
                    s.parent_id,
                    owner.app,
                    owner.service,
                    resource,
                    s.name,
                    s.kind,
                    s.start,
                    s.duration,
                    s.error,
                    s.message,
                    json(&s.attrs),
                    events,
                    entry
                ])?;
            }
        }
        Ok(())
    }

    // --- metrics -------------------------------------------------------------------------

    fn metrics(&mut self, tx: &Transaction, cfg: &Config, list: Vec<(Attrs, Vec<Metric>)>) -> Result<()> {
        let mut windows = HashSet::new();
        for (attrs, metrics) in list {
            let container = text(&attrs, "container.id").to_owned();
            // An app's own metrics can name its container too; they belong to the service.
            let owner = if text(&attrs, "container.name").is_empty() || attrs.contains_key("service.name") {
                Self::owner(cfg, &attrs, "host")
            } else {
                let ts = metrics.iter().map(|m| m.point.ts / NS).max().unwrap_or_else(now);
                match Self::container(tx, cfg, &attrs, ts)? {
                    Some(owner) => owner,
                    None => continue,
                }
            };
            // SDK counters start at 0 with the app, so their first value counts. The
            // Collector's counters were running before.
            let from_zero = attrs.contains_key("telemetry.sdk.name");
            let mut checks = BTreeMap::<String, Check>::new();
            for m in metrics {
                if m.name.starts_with("httpcheck.") {
                    read_check(&mut checks, &m);
                } else if m.name == "container.cpu.usage.total" {
                    if let Some(m) = self.cpu_percent(&container, m) {
                        self.add(tx, &owner, m, false, &mut windows)?;
                    }
                } else {
                    self.add(tx, &owner, m, from_zero, &mut windows)?;
                }
            }
            for (url, check) in checks {
                self.write_check(tx, cfg, &url, check, &mut windows)?;
            }
        }
        for w in windows {
            tx.prepare_cached("INSERT OR IGNORE INTO dirty VALUES (300, ?)")?.execute([w])?;
        }
        Ok(())
    }

    /// CPU use as people know it: 100 is one busy core.
    fn cpu_percent(&mut self, container: &str, m: Metric) -> Option<Metric> {
        let (ts, total) = (m.point.ts, m.point.sum);
        if self.cpu.len() > 1_000 {
            self.cpu.clear();
        }
        let (before, was) = self.cpu.insert(container.to_owned(), (ts, total))?;
        if ts <= before || total < was {
            return None;
        }
        let point = Point { sum: (total - was) / (ts - before) as f64 * 100.0, ..m.point };
        Some(Metric { name: "container.cpu.percent".into(), unit: "%".into(), kind: Kind::Gauge, cumulative: false, point, ..m })
    }

    fn write_check(&mut self, tx: &Transaction, cfg: &Config, url: &str, c: Check, windows: &mut HashSet<i64>) -> Result<()> {
        if c.ts == 0 {
            return Ok(());
        }
        let app = cfg.app_of_check(url).map_or_else(|| "host".to_owned(), |a| a.id.clone());
        tx.prepare_cached(
            "INSERT INTO checks VALUES (?1, ?2, ?3, ?4, ?3, ?5, ?6, ?7, ?8)
             ON CONFLICT (url) DO UPDATE SET app = ?2, ts = ?3, up = ?4, status = ?5, error = ?6, ms = ?7,
               cert_seconds = coalesce(?8, cert_seconds), since = CASE WHEN up = ?4 THEN since ELSE ?3 END
             WHERE ts < ?3",
        )?
        .execute(params![url, app, c.ts, c.up, c.status, c.error, c.ms, c.cert])?;
        let owner = Owner { app, service: String::new() };
        let attrs: Attrs = [("url".to_owned(), Value::from(url))].into_iter().collect();
        for (name, unit, v) in [("check.up", "1", Some(f64::from(u8::from(c.up)))), ("check.duration", "ms", c.ms)] {
            let Some(v) = v else { continue };
            let point = Point { ts: c.ts * NS, count: 1.0, sum: v, ..Point::default() };
            let m = Metric {
                name: name.into(),
                unit: unit.into(),
                kind: Kind::Gauge,
                cumulative: false,
                attrs: attrs.clone(),
                bounds: vec![],
                point,
            };
            self.add(tx, &owner, m, false, windows)?;
        }
        Ok(())
    }

    /// Adds one point to its series.
    fn add(&mut self, tx: &Transaction, owner: &Owner, m: Metric, from_zero: bool, windows: &mut HashSet<i64>) -> Result<()> {
        let now = now();
        let ts = m.point.ts / NS;
        if ts < now - RAW_SECONDS || ts > now + 300 {
            return Ok(());
        }
        let kind = kind_name(&m.kind);
        let key = (m.name, owner.app.clone(), owner.service.clone(), json(&m.attrs), kind);
        let series = match self.series.entry(key) {
            Entry::Occupied(e) => e.into_mut(),
            Entry::Vacant(e) => {
                let (name, app, service, attrs, _) = e.key();
                let found = tx
                    .prepare_cached(
                        "SELECT id, bounds, last FROM series WHERE name = ? AND app = ? AND service = ? AND attrs = ? AND kind = ?",
                    )?
                    .query_row(params![name, app, service, attrs, kind], |r| {
                        Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?))
                    })
                    .optional()?;
                let series = if let Some((id, bounds, last)) = found {
                    let last = last.and_then(|l| serde_json::from_str::<(i64, f64, f64, Vec<f64>)>(&l).ok());
                    let last = last.map(|(ts, count, sum, buckets)| Point { ts, count, sum, buckets, ..Point::default() });
                    Series { id, bounds: serde_json::from_str(&bounds).unwrap_or_default(), last, changed: false }
                } else {
                    let group = (name.clone(), app.clone());
                    let count = match self.counts.entry(group.clone()) {
                        Entry::Occupied(c) => c.into_mut(),
                        Entry::Vacant(c) => {
                            c.insert(tx.query_row("SELECT count(*) FROM series WHERE name = ? AND app = ?", params![name, app], |r| {
                                r.get::<_, i64>(0).map(|n| n as usize)
                            })?)
                        }
                    };
                    if *count >= MAX_SERIES {
                        if self.full.insert(group) {
                            eprintln!("warning: {name} of {app} has over {MAX_SERIES} label combinations; new ones are dropped");
                        }
                        return Ok(());
                    }
                    *count += 1;
                    tx.execute(
                        "INSERT INTO series (app, service, name, unit, kind, attrs, bounds) VALUES (?, ?, ?, ?, ?, ?, ?)",
                        params![app, service, name, m.unit, kind, attrs, json(&m.bounds)],
                    )?;
                    Series { id: tx.last_insert_rowid(), bounds: m.bounds.clone(), last: None, changed: false }
                };
                e.insert(series)
            }
        };

        let mut point = m.point;
        if point.buckets.len() != series.bounds.len() + 1 || m.bounds != series.bounds {
            point.buckets.clear();
        }
        if m.cumulative {
            let total = point.clone();
            let Some(increase) = increase(&m.kind, series.last.as_ref(), point, from_zero && total.start / NS > now - 900) else {
                // Nothing to compare with, or a repeat.
                if series.last.as_ref().is_none_or(|l| l.ts < total.ts) {
                    series.last = Some(total);
                    series.changed = true;
                }
                return Ok(());
            };
            series.last = Some(total);
            series.changed = true;
            point = increase;
        }
        // No row for "nothing happened": a gap in a counter reads as 0.
        if m.kind != Kind::Gauge && point.sum == 0.0 && (m.kind == Kind::Counter || point.count == 0.0) {
            return Ok(());
        }
        let buckets = (!point.buckets.is_empty()).then(|| json(&point.buckets));
        // A repeated delivery must not count twice; that is the price for apps that send two
        // points within one second.
        tx.prepare_cached("INSERT OR REPLACE INTO points VALUES (?, ?, ?, ?, ?, ?, ?)")?.execute(params![
            series.id,
            ts,
            point.count,
            point.sum,
            point.min,
            point.max,
            buckets
        ])?;
        windows.insert(ts / 300 * 300);
        Ok(())
    }
}

fn read_check(checks: &mut BTreeMap<String, Check>, m: &Metric) {
    let url = text(&m.attrs, "http.url");
    let c = checks.entry(url.to_owned()).or_default();
    let v = m.point.sum;
    match m.name.as_str() {
        "httpcheck.status" => {
            c.ts = m.point.ts / NS;
            c.up |= v == 1.0 && text(&m.attrs, "http.status_class") == "2xx";
            if v == 1.0 {
                c.status = m.attrs.get("http.status_code").and_then(Value::as_i64);
            }
        }
        "httpcheck.error" if v > 0.0 => text(&m.attrs, "error.message").clone_into(&mut c.error),
        "httpcheck.duration" => c.ms = Some(if m.unit == "s" { v * 1000.0 } else { v }),
        "httpcheck.tls.cert_remaining" => c.cert = Some(v),
        _ => {}
    }
}

/// How much a running total grew since the last one. A smaller total means a restart from 0.
/// None when there is nothing to compare with.
fn increase(kind: &Kind, last: Option<&Point>, total: Point, from_zero: bool) -> Option<Point> {
    let Some(last) = last else { return from_zero.then_some(total) };
    if total.ts <= last.ts {
        return None;
    }
    if total.count < last.count || total.sum < last.sum {
        return Some(total);
    }
    let buckets = if total.buckets.len() == last.buckets.len() {
        total.buckets.iter().zip(&last.buckets).map(|(a, b)| (a - b).max(0.0)).collect()
    } else {
        Vec::new()
    };
    // A counter's point is always one value; a histogram's holds many.
    let count = if *kind == Kind::Counter { 1.0 } else { total.count - last.count };
    Some(Point { count, sum: total.sum - last.sum, buckets, ..total })
}
