//! What state the server and every app are in, from the newest telemetry.

use std::collections::{BTreeMap, HashMap};

use anyhow::Result;
use rusqlite::Connection;
use serde::Serialize;

use crate::{
    config::Config,
    metrics::{growth, latest},
    otlp::text,
};

/// Older than this is not "now": two missed rounds of the Collector, and some.
pub const FRESH: i64 = 100;
/// Containers that lived shorter than this were one-off jobs, and may be gone.
const JOB: i64 = 600;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Ok,
    Warning,
    Down,
    /// No check and no container tells.
    Unknown,
}

#[derive(Debug, Serialize)]
pub struct Container {
    pub name: String,
    pub service: String,
    pub image: String,
    pub running: bool,
    /// healthy, unhealthy, starting or "" without a Docker health check.
    pub health: String,
    pub cpu: Option<f64>,
    pub memory: Option<f64>,
    pub memory_limit: Option<f64>,
    pub uptime: Option<f64>,
    pub restarts: f64,
    pub last_seen: i64,
}

#[derive(Debug, Serialize)]
pub struct Check {
    pub url: String,
    pub up: bool,
    pub fresh: bool,
    pub since: i64,
    pub status: Option<i64>,
    pub error: String,
    pub ms: Option<f64>,
    pub cert_days: Option<f64>,
}

#[derive(Debug, Serialize)]
pub struct App {
    pub id: String,
    pub name: String,
    pub host: Option<String>,
    /// Listed in the config. Others are only found by their telemetry.
    pub configured: bool,
    pub state: State,
    pub reasons: Vec<String>,
    pub containers: Vec<Container>,
    /// The app's `service.name`s that sent logs lately.
    pub services: Vec<String>,
    pub checks: Vec<Check>,
    /// Error logs in the last hour.
    pub errors: i64,
}

#[derive(Debug, Default, Serialize)]
pub struct Host {
    pub cpu: Option<f64>,
    pub memory: Option<f64>,
    pub memory_total: Option<f64>,
    pub disk: Option<f64>,
    pub disk_free: Option<f64>,
    pub load: Option<f64>,
    pub cores: Option<f64>,
}

/// When the Collector last reported containers; 0 for never.
pub fn last_report(db: &Connection) -> Result<i64> {
    Ok(db.query_row(
        "SELECT max(coalesce((SELECT max(last_seen) FROM containers), 0), coalesce((SELECT max(ts) FROM checks), 0))",
        [],
        |r| r.get(0),
    )?)
}

pub fn host(db: &Connection, now: i64) -> Result<Host> {
    let since = now - FRESH;
    let value = |name: &str, label: &str, want: &[&str]| -> Result<Option<f64>> {
        let all = latest(db, name, since)?;
        let found: Vec<f64> = all.iter().filter(|l| label.is_empty() || want.contains(&text(&l.attrs, label))).map(|l| l.value).collect();
        Ok((!found.is_empty()).then(|| found.iter().sum()))
    };
    Ok(Host {
        cpu: value("system.cpu.utilization", "state", &["idle", "wait"])?.map(|idle| (1.0 - idle) * 100.0),
        memory: value("system.memory.utilization", "state", &["used"])?.map(|v| v * 100.0),
        memory_total: value("system.memory.limit", "", &[])?,
        disk: value("system.filesystem.utilization", "", &[])?.map(|v| v * 100.0),
        disk_free: value("system.filesystem.usage", "state", &["free"])?,
        load: value("system.cpu.load_average.5m", "", &[])?,
        cores: value("system.cpu.logical.count", "", &[])?,
    })
}

pub fn apps(db: &Connection, cfg: &Config, now: i64) -> Result<Vec<App>> {
    let since = now - FRESH;
    let by_service = |name: &str| -> Result<HashMap<(String, String), f64>> {
        Ok(latest(db, name, since)?.into_iter().map(|l| ((l.app, l.service), l.value)).collect())
    };
    let (cpu, memory, limit, uptime) = (
        by_service("container.cpu.percent")?,
        by_service("container.memory.usage.total")?,
        by_service("container.memory.usage.limit")?,
        by_service("container.uptime")?,
    );
    let health: HashMap<(String, String), String> = latest(db, "container.state.health.status", since)?
        .into_iter()
        .filter(|l| l.value > 0.0)
        .map(|l| ((l.app, l.service), text(&l.attrs, "container.state.health.state").to_owned()))
        .collect();
    let restarts = growth(db, "container.restarts", now - 86_400)?;

    let mut out: BTreeMap<String, App> = BTreeMap::new();
    let mut app = |id: &str, f: &mut dyn FnMut(&mut App)| {
        f(out.entry(id.to_owned()).or_insert_with(|| {
            let known = cfg.app(id);
            App {
                id: id.to_owned(),
                name: known.map_or(id, |a| a.name()).to_owned(),
                host: known.and_then(|a| a.host.clone()),
                configured: known.is_some(),
                state: State::Unknown,
                reasons: Vec::new(),
                containers: Vec::new(),
                services: Vec::new(),
                checks: Vec::new(),
                errors: 0,
            }
        }))
    };
    for a in &cfg.file.apps {
        app(&a.id, &mut |_| {});
    }

    // The newest container of each service; older ones were replaced by a deploy.
    let report = last_report(db)?;
    let mut stmt = db.prepare_cached(
        "SELECT name, app, service, image, first_seen, max(last_seen), (SELECT max(first_seen) FROM containers o WHERE o.app = c.app)
         FROM containers c WHERE last_seen > ? GROUP BY app, service ORDER BY app, service",
    )?;
    let mut rows = stmt.query([now - 86_400])?;
    while let Some(r) = rows.next()? {
        let key: (String, String) = (r.get(1)?, r.get(2)?);
        let (first, last, newest): (i64, i64, i64) = (r.get(4)?, r.get(5)?, r.get(6)?);
        let running = last > report - FRESH;
        // Gone for good: a finished job, or a service that the app's next deploy dropped.
        if !running && (last - first < JOB || newest > last - 120) {
            continue;
        }
        let c = Container {
            name: r.get(0)?,
            service: key.1.clone(),
            image: r.get(3)?,
            running,
            health: health.get(&key).cloned().unwrap_or_default(),
            cpu: cpu.get(&key).copied(),
            memory: memory.get(&key).copied(),
            memory_limit: limit.get(&key).copied(),
            uptime: uptime.get(&key).copied(),
            restarts: restarts.get(&key).copied().unwrap_or(0.0),
            last_seen: last,
        };
        let mut c = Some(c);
        app(&key.0, &mut |a| a.containers.extend(c.take()));
    }

    let mut stmt = db.prepare_cached("SELECT DISTINCT app, service FROM resources WHERE seen > ? ORDER BY app, service")?;
    let mut rows = stmt.query([now - 7 * 86_400])?;
    while let Some(r) = rows.next()? {
        let (id, mut service): (String, String) = (r.get(0)?, r.get(1)?);
        app(&id, &mut |a| a.services.push(std::mem::take(&mut service)));
    }

    let mut stmt = db.prepare_cached("SELECT url, app, ts, up, since, status, error, ms, cert_seconds FROM checks ORDER BY url")?;
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        let id: String = r.get(1)?;
        if cfg.app(&id).is_none() {
            continue;
        }
        let mut c = Some(Check {
            url: r.get(0)?,
            fresh: r.get::<_, i64>(2)? > now - FRESH,
            up: r.get(3)?,
            since: r.get(4)?,
            status: r.get(5)?,
            error: r.get(6)?,
            ms: r.get(7)?,
            cert_days: r.get::<_, Option<f64>>(8)?.map(|s| s / 86_400.0),
        });
        app(&id, &mut |a| a.checks.extend(c.take()));
    }

    let mut stmt = db.prepare_cached("SELECT app, count(*) FROM logs INDEXED BY logs_ts WHERE ts >= ? AND severity >= 17 GROUP BY app")?;
    let mut rows = stmt.query([(now - 3600) * 1_000_000_000])?;
    while let Some(r) = rows.next()? {
        let (id, n): (String, i64) = (r.get(0)?, r.get(1)?);
        if id != "host" {
            app(&id, &mut |a| a.errors = n);
        }
    }

    Ok(out.into_values().map(judge).collect())
}

/// The state follows from the checks and containers, with the reasons in words.
fn judge(mut a: App) -> App {
    let mut why = Vec::new();
    let mut state = State::Unknown;
    let mut raise = |s: State| {
        state = match (state, s) {
            (State::Down, _) | (_, State::Down) => State::Down,
            (State::Warning, _) | (_, State::Warning) => State::Warning,
            (State::Ok, _) | (_, State::Ok) => State::Ok,
            _ => State::Unknown,
        }
    };
    for c in a.checks.iter().filter(|c| c.fresh) {
        raise(if c.up { State::Ok } else { State::Down });
        if !c.up {
            why.push(format!(
                "{} {}",
                short(&c.url),
                match (c.status, c.error.as_str()) {
                    (Some(s), _) => format!("answers with {s}"),
                    (None, "") => "does not answer".into(),
                    (None, e) => format!("does not answer ({})", e.rsplit(": ").next().unwrap_or(e)),
                }
            ));
        }
    }
    let running = a.containers.iter().filter(|c| c.running).count();
    for c in &a.containers {
        if !c.running {
            raise(if running == 0 { State::Down } else { State::Warning });
            why.push(format!("{} is not running", c.service));
        } else if c.health == "unhealthy" {
            raise(State::Warning);
            why.push(format!("{} is unhealthy", c.service));
        } else {
            raise(State::Ok);
        }
    }
    (a.state, a.reasons) = (state, why);
    a
}

/// A URL without the scheme, as shown to people.
pub fn short(url: &str) -> &str {
    url.split_once("://").map_or(url, |(_, rest)| rest)
}
