//! Alert rules, and the notifications about them.

use std::{collections::HashSet, sync::Arc, time::Duration};

use anyhow::Result;
use rusqlite::{Connection, params};
use serde::Serialize;
use serde_json::{Value, json};

use crate::{
    config::Config,
    metrics::{growth, lowest},
    otlp::text,
    ports::{self, Reach},
    reader::Reader,
    status::{self, FRESH, State},
    store::{Store, now},
    traffic,
};

/// A failed check or container counts after this long; deploys take less.
const GRACE: i64 = 90;

/// What the rules look at; also shown in the UI.
pub const RULES: &[(&str, &str)] = &[
    ("App down", "A health check fails, or every container is gone, for 90 seconds"),
    ("Container", "One is unhealthy or missing for 90 seconds, restarted in the last 15 minutes, or near its memory limit for 5 minutes"),
    ("Failing requests", "At least 10, and 5% of an app's requests, within 5 minutes"),
    ("Error logs", "Many error entries from one app within 5 minutes"),
    (
        "Suspicious client",
        "A device on the tailnet or the local network floods an app or looks for weak spots. The internet does that all day, so it is only listed",
    ),
    ("Open port", "One can be reached from the local network and is not in expected_ports"),
    ("Certificate", "It expires soon"),
    ("Server", "Disk nearly full; memory high for 5 minutes; CPU busy for 10 minutes"),
    ("No telemetry", "The Collector has sent nothing for 3 minutes"),
];

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Alert {
    pub key: String,
    pub app: String,
    pub severity: &'static str,
    pub title: String,
    pub detail: String,
}

fn bytes(n: f64) -> String {
    let (mut n, mut unit) = (n, 0);
    while n >= 1024.0 && unit < 4 {
        n /= 1024.0;
        unit += 1;
    }
    format!("{n:.1} {}", ["B", "KB", "MB", "GB", "TB"][unit])
}

/// Everything that is wrong now.
pub fn evaluate(db: &Connection, cfg: &Config, now: i64) -> Result<Vec<Alert>> {
    let mut out = Vec::new();
    let mut add = |key: String, app: &str, severity, title: String, detail: String| {
        out.push(Alert { key, app: app.to_owned(), severity, title, detail });
    };
    let l = &cfg.limits;

    for a in status::apps(db, cfg, now)?.iter().filter(|a| a.configured) {
        let failing = a.checks.iter().any(|c| c.fresh && !c.up && now - c.since >= GRACE);
        let gone = |c: &status::Container| !c.running && now - c.last_seen >= GRACE;
        let all_gone = !a.containers.is_empty() && a.containers.iter().all(gone);
        if a.state == State::Down && (failing || all_gone) {
            add(format!("down:{}", a.id), &a.id, "critical", format!("{} is down", a.name), a.reasons.join("; "));
        }
        for c in &a.containers {
            let name = if a.containers.len() > 1 { format!("{}/{}", a.name, c.service) } else { a.name.clone() };
            let key = |rule: &str| format!("{rule}:{}/{}", a.id, c.service);
            if gone(c) && !all_gone {
                add(key("missing"), &a.id, "critical", format!("{name} is not running"), "Its container is gone.".into());
            }
            if c.health == "unhealthy" {
                add(key("unhealthy"), &a.id, "warning", format!("{name} is unhealthy"), "Docker's own health check fails.".into());
            }
        }
        for c in a.checks.iter().filter(|c| c.fresh) {
            if let Some(days) = c.cert_days.filter(|d| *d < l.cert_days) {
                let host = status::short(&c.url).split('/').next().unwrap_or("").to_owned();
                add(
                    format!("cert:{host}"),
                    &a.id,
                    if days < 3.0 { "critical" } else { "warning" },
                    format!("The certificate of {host} expires soon"),
                    format!("{:.0} days left. It should have renewed itself.", days.max(0.0)),
                );
            }
        }
    }

    for ((app, service), n) in growth(db, "container.restarts", now - 900)? {
        if n >= 1.0 {
            add(
                format!("restart:{app}/{service}"),
                &app,
                "warning",
                format!("{app}/{service} restarted"),
                format!("{n:.0} times in 15 minutes. Check its logs."),
            );
        }
    }
    for (m, n) in lowest(db, "container.memory.percent", now - 300)? {
        if n >= 5 && m.value >= l.container_memory_percent {
            add(
                format!("memory:{}/{}", m.app, m.service),
                &m.app,
                "warning",
                format!("{}/{} is near its memory limit", m.app, m.service),
                format!("Above {:.0}% for 5 minutes.", m.value),
            );
        }
    }

    let mut stmt = db.prepare_cached(
        "SELECT app, count(*) FROM logs INDEXED BY logs_ts WHERE ts >= ? AND severity >= 17 GROUP BY app HAVING count(*) >= ?",
    )?;
    let mut rows = stmt.query(params![(now - 300) * 1_000_000_000, l.error_logs_5m])?;
    while let Some(r) = rows.next()? {
        let (app, n): (String, i64) = (r.get(0)?, r.get(1)?);
        add(format!("errors:{app}"), &app, "warning", format!("{app} logs many errors"), format!("{n} in 5 minutes."));
    }

    for (app, n, failed) in crate::traces::failures(db, now - 300)? {
        if failed >= 10 && failed * 20 >= n {
            add(format!("requests:{app}"), &app, "warning", format!("{app} fails many requests"), format!("{failed} of {n} in 5 minutes."));
        }
    }

    for c in traffic::summary(db, cfg, now - 900, now)?.clients.iter().filter(|c| c.private && !c.flags.is_empty()) {
        add(
            format!("client:{}", c.address),
            "host",
            "warning",
            format!("Suspicious requests from {}", c.address),
            format!("{}.", c.flags.join("; ")),
        );
    }
    for p in cfg.host_proc.as_deref().map(ports::read).unwrap_or_default() {
        if matches!(p.reach, Reach::All | Reach::Lan) && !cfg.file.expected_ports.contains(&p.port) {
            add(
                format!("port:{}", p.port),
                "host",
                "warning",
                format!("Port {} is open", p.port),
                "It can be reached from the local network. If that is intended, add it to expected_ports.".into(),
            );
        }
    }

    let host = status::host(db, now)?;
    if let Some(used) = host.disk.filter(|d| *d >= l.disk_percent) {
        add(
            "disk".into(),
            "host",
            if used >= (l.disk_percent + 10.0).min(98.0) { "critical" } else { "warning" },
            format!("The disk is {used:.0}% full"),
            format!("{} free.", bytes(host.disk_free.unwrap_or(0.0))),
        );
    }
    for (m, n) in lowest(db, "system.memory.utilization", now - 300)? {
        if n >= 5 && text(&m.attrs, "state") == "used" && m.value * 100.0 >= l.memory_percent {
            add(
                "host-memory".into(),
                "host",
                "warning",
                "The server's memory is nearly full".into(),
                format!("Above {:.0}% for 5 minutes.", m.value * 100.0),
            );
        }
    }
    let busy: Option<f64> = db.query_row(
        "SELECT CASE WHEN count(*) >= 10 THEN min(busy) END FROM (
           SELECT 100 * (1 - sum(p.sum)) AS busy FROM series s CROSS JOIN points p ON p.series = s.id AND p.ts >= ?
           WHERE s.name = 'system.cpu.utilization' AND json_extract(s.attrs, '$.state') IN ('idle', 'wait') GROUP BY p.ts)",
        [now - 600],
        |r| r.get(0),
    )?;
    if let Some(busy) = busy.filter(|b| *b >= l.cpu_percent) {
        add("host-cpu".into(), "host", "warning", "The server's CPU is busy".into(), format!("Above {busy:.0}% for 10 minutes."));
    }
    Ok(out)
}

/// The alerts that started, and app and title of those that ended.
pub type Changes = (Vec<Alert>, Vec<(String, String)>);

/// Saves what is different from the last time.
pub fn apply(db: &mut Connection, found: Vec<Alert>, now: i64) -> Result<Changes> {
    let tx = db.transaction()?;
    // The same port on IPv4 and IPv6 is one problem.
    let mut keys = HashSet::new();
    let found: Vec<Alert> = found.into_iter().filter(|a| keys.insert(a.key.clone())).collect();
    let active: Vec<(String, String, String)> = tx
        .prepare("SELECT key, app, title FROM alerts WHERE resolved IS NULL")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<_, _>>()?;
    let mut ended = Vec::new();
    for (key, app, title) in active {
        if !found.iter().any(|a| a.key == key) {
            tx.execute("UPDATE alerts SET resolved = ? WHERE key = ? AND resolved IS NULL", params![now, key])?;
            ended.push((app, title));
        }
    }
    let mut started = Vec::new();
    for a in found {
        let changed = tx.execute(
            "UPDATE alerts SET severity = ?, title = ?, detail = ? WHERE key = ? AND resolved IS NULL",
            params![a.severity, a.title, a.detail, a.key],
        )?;
        if changed == 0 {
            tx.execute(
                "INSERT INTO alerts (key, app, severity, title, detail, started) VALUES (?, ?, ?, ?, ?, ?)",
                params![a.key, a.app, a.severity, a.title, a.detail, now],
            )?;
            started.push(a);
        }
    }
    tx.commit()?;
    Ok((started, ended))
}

/// Active alerts first, then the newest of the past.
pub fn list(db: &Connection, app: Option<&str>, limit: i64) -> Result<Vec<Value>> {
    let mut stmt = db.prepare_cached(
        "SELECT id, app, severity, title, detail, started, resolved FROM alerts WHERE ?1 IS NULL OR app = ?1
         ORDER BY resolved IS NOT NULL, started DESC LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![app, limit], |r| {
        Ok(json!({
            "id": r.get::<_, i64>(0)?, "app": r.get::<_, String>(1)?, "severity": r.get::<_, String>(2)?, "title": r.get::<_, String>(3)?,
            "detail": r.get::<_, String>(4)?, "started": r.get::<_, i64>(5)?, "resolved": r.get::<_, Option<i64>>(6)?,
        }))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(10))).user_agent("homelab-telemetry").build().into()
}

fn notify(http: &ureq::Agent, cfg: &Config, title: &str, body: &str, app: &str, priority: &str, tag: &str) {
    let Some(url) = &cfg.ntfy_url else { return };
    // As query parameters, because header values can't hold every character.
    let mut req = http.post(url).query("title", title).query("priority", priority).query("tags", tag);
    if let Some(base) = &cfg.public_url {
        req = req.query("click", if app.is_empty() || app == "host" { format!("{base}/alerts") } else { format!("{base}/apps/{app}") });
    }
    if let Some(token) = &cfg.ntfy_token {
        req = req.header("Authorization", format!("Bearer {token}"));
    }
    if let Err(e) = req.send(if body.is_empty() { title } else { body }) {
        eprintln!("warning: notification failed: {e}");
    }
}

/// Checks the rules twice a minute, for as long as the process runs.
pub async fn run(cfg: Arc<Config>, reader: Reader, store: Store) {
    let http = agent();
    let started_at = now();
    let mut every = tokio::time::interval(Duration::from_secs(30));
    let mut round = 0u32;
    loop {
        every.tick().await;
        // After a start, first let the Collector deliver what it held back.
        if now() - started_at < 2 * FRESH {
            continue;
        }
        round += 1;
        if let Err(e) = check(&cfg, &reader, &store, &http, round).await {
            eprintln!("error: alerts: {e:#}");
        }
    }
}

async fn check(cfg: &Arc<Config>, reader: &Reader, store: &Store, http: &ureq::Agent, round: u32) -> Result<()> {
    let now = now();
    let c = cfg.clone();
    // None: nothing arrives. No rule can tell anything then, so other alerts stay as they are.
    let found = reader.run(move |db| (now - status::last_report(db)? < 180).then(|| evaluate(db, &c, now)).transpose()).await?;
    let silent = found.is_none();
    let changes = store
        .run(move |w| match found {
            Some(found) => apply(&mut w.db, found, now),
            None => no_telemetry(&w.db, now),
        })
        .await;
    // A full queue: the next round will do.
    let Ok(changes) = changes else { return Ok(()) };
    let (started, ended) = changes?;
    let (cfg, http) = (cfg.clone(), http.clone());
    tokio::task::spawn_blocking(move || {
        for a in started {
            let (priority, tag) = if a.severity == "critical" { ("high", "rotating_light") } else { ("default", "warning") };
            notify(&http, &cfg, &a.title, &a.detail, &a.app, priority, tag);
        }
        for (app, title) in ended {
            notify(&http, &cfg, &format!("Resolved: {title}"), "", &app, "low", "white_check_mark");
        }
        if let Some(url) = cfg.heartbeat_url.as_ref().filter(|_| !silent && round.is_multiple_of(2))
            && let Err(e) = http.get(url).call()
        {
            eprintln!("warning: heartbeat failed: {e}");
        }
    })
    .await?;
    Ok(())
}

fn no_telemetry(db: &Connection, now: i64) -> Result<Changes> {
    let a = Alert {
        key: "silent".into(),
        app: "host".into(),
        severity: "critical",
        title: "No telemetry arrives".into(),
        detail: "The Collector has sent nothing for 3 minutes, so other problems go unnoticed.".into(),
    };
    let new = db.execute(
        "INSERT OR IGNORE INTO alerts (key, app, severity, title, detail, started) VALUES (?, ?, ?, ?, ?, ?)",
        params![a.key, a.app, a.severity, a.title, a.detail, now],
    )?;
    Ok((if new > 0 { vec![a] } else { vec![] }, vec![]))
}
