//! `homelab-telemetry demo`: a made-up server, to work on the UI without one.

use std::{f64::consts::TAU, time::Duration};

use anyhow::{Result, anyhow};
use serde_json::{Value, json};

use crate::{
    config::{self, Config},
    otlp::{Attrs, Kind, Log, Metric, Point},
    store::{Batch, Store, now},
};

const NS: i64 = 1_000_000_000;
const HOURS: i64 = 30;
/// App, services with their usual memory in MB.
const APPS: &[(&str, &[(&str, f64)])] = &[
    ("shop", &[("api", 190.0), ("db", 82.0), ("jobs", 41.0)]),
    ("photos", &[("photos", 320.0)]),
    ("recipes", &[("web", 58.0), ("search", 120.0)]),
    ("notes", &[("notes", 37.0)]),
    ("edge", &[("caddy", 62.0)]),
];

/// What sends logs: app, `service.name`, entries per minute.
const SENDERS: &[(&str, &str, f64)] = &[
    ("shop", "shop-api", 3.2),
    ("shop", "shop-jobs", 0.7),
    ("photos", "photos", 5.3),
    ("recipes", "recipes", 1.5),
    ("notes", "notes", 0.6),
];

fn sender(app: &str, service: &str) -> Attrs {
    attrs(json!({ "service.name": service, "service.version": format!("{app}-demo"), "telemetry.sdk.name": "opentelemetry" }))
}

pub fn configure(cfg: &mut Config) -> Result<()> {
    cfg.db = std::env::temp_dir().join("homelab-telemetry-demo.db");
    for end in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{end}", cfg.db.display()));
    }
    cfg.ntfy_url = None;
    cfg.heartbeat_url = None;
    cfg.file = config::File::default();
    cfg.file.apps = serde_json::from_value(json!([
        { "id": "shop", "services": ["shop-api", "shop-jobs"], "host": "shop.example.com", "checks": ["http://shop:8080/health", "https://shop.example.com/"] },
        { "id": "photos", "host": "photos.example.com", "checks": ["https://photos.example.com/"] },
        { "id": "recipes", "host": "recipes.example.com", "checks": ["http://recipes:3000/health"] },
        { "id": "notes", "host": "notes.example.com", "checks": ["http://notes:8080/health"] },
        { "id": "edge", "name": "caddy" },
    ]))?;
    Ok(())
}

/// Small, and the same on every run.
struct Random(u64);

impl Random {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
    fn pick<'a, T>(&mut self, list: &'a [T]) -> &'a T {
        &list[(self.next() * list.len() as f64) as usize]
    }
}

fn attrs(v: Value) -> Attrs {
    match v {
        Value::Object(m) => m,
        _ => Attrs::new(),
    }
}

fn container(app: &str, service: &str) -> Attrs {
    let id: String = format!("{app}{service}").bytes().cycle().take(32).map(|b| format!("{b:02x}")).collect();
    attrs(json!({
        "container.id": id,
        "container.name": format!("{app}-{service}-1"),
        "container.image.name": format!("ghcr.io/example/{app}:{}", "3f2a9c1e5b7d4f60a1b2c3d4e5f60718293a4b5c"),
        "container.label.com.docker.compose.project": app,
        "container.label.com.docker.compose.service": service,
    }))
}

fn gauge(name: &str, ts: i64, labels: Value, v: f64) -> Metric {
    let point = Point { ts: ts * NS, count: 1.0, sum: v, ..Point::default() };
    Metric { name: name.into(), unit: String::new(), kind: Kind::Gauge, cumulative: false, attrs: attrs(labels), bounds: vec![], point }
}

/// Busier by day, with noise.
fn wave(ts: i64, r: &mut Random) -> f64 {
    let day = (ts % 86_400) as f64 / 86_400.0;
    0.55 - 0.4 * (TAU * day).cos() + 0.15 * r.next()
}

fn metrics(ts: i64, r: &mut Random) -> Vec<(Attrs, Vec<Metric>)> {
    let mut out = Vec::new();
    let recent = ts > now() - 1500;
    for (app, services) in APPS {
        for (service, memory) in *services {
            let sick = *app == "recipes" && *service == "search" && recent;
            let used = memory * (0.9 + 0.2 * wave(ts, r)) * if sick { 1.9 } else { 1.0 };
            let limit = memory * 2.0;
            let mut list = vec![
                gauge("container.cpu.percent", ts, json!({}), wave(ts, r) * memory / 40.0),
                gauge("container.memory.usage.total", ts, json!({}), used * 1e6),
                gauge("container.memory.usage.limit", ts, json!({}), limit * 1e6),
                gauge("container.memory.percent", ts, json!({}), used / limit * 100.0),
                gauge("container.uptime", ts, json!({}), 4e5),
            ];
            for state in ["starting", "healthy", "unhealthy"] {
                let is = if sick { "unhealthy" } else { "healthy" };
                list.push(gauge(
                    "container.state.health.status",
                    ts,
                    json!({ "container.state.health.state": state }),
                    f64::from(u8::from(state == is)),
                ));
            }
            out.push((container(app, service), list));
        }
    }
    let (cpu, memory) = (0.05 + 0.3 * wave(ts, r), 0.3 + 0.08 * wave(ts, r));
    let mut host = vec![
        gauge("system.cpu.load_average.5m", ts, json!({}), cpu * 4.0),
        gauge("system.cpu.logical.count", ts, json!({}), 4.0),
        gauge("system.memory.limit", ts, json!({}), 8.2e9),
        gauge("system.filesystem.utilization", ts, json!({ "mountpoint": "/" }), 0.16),
        gauge("system.memory.utilization", ts, json!({ "state": "used" }), memory),
        gauge("system.memory.utilization", ts, json!({ "state": "free" }), 1.0 - memory),
        gauge("system.filesystem.usage", ts, json!({ "mountpoint": "/", "state": "free" }), 9.3e10),
    ];
    for (direction, v) in [("receive", 9e5), ("transmit", 3e5)] {
        let mut m = gauge("system.network.io", ts, json!({ "direction": direction }), v * wave(ts, r));
        (m.kind, m.unit) = (Kind::Counter, "By".into());
        host.push(m);
    }
    for (state, v) in [("idle", 1.0 - cpu - 0.01), ("wait", 0.01), ("user", cpu * 0.7), ("system", cpu * 0.3)] {
        host.push(gauge("system.cpu.utilization", ts, json!({ "state": state }), v));
    }
    for (url, days) in [
        ("http://shop:8080/health", None),
        ("https://shop.example.com/", Some(61.0)),
        ("https://photos.example.com/", Some(9.4)),
        ("http://recipes:3000/health", None),
        ("http://notes:8080/health", None),
    ] {
        let up = !(url.contains("notes") && ((ts / 600) % 97 == 3 || ts > now() - 400));
        for class in ["2xx", "4xx", "5xx"] {
            let mut labels = json!({ "http.url": url, "http.status_class": class });
            let hit = class == if up { "2xx" } else { "5xx" };
            if hit {
                labels["http.status_code"] = json!(if up { 200 } else { 503 });
            }
            host.push(gauge("httpcheck.status", ts, labels, f64::from(u8::from(hit))));
        }
        host.push(Metric {
            unit: "ms".into(),
            ..gauge("httpcheck.duration", ts, json!({ "http.url": url }), 4.0 + 30.0 * r.next() * wave(ts, r))
        });
        if let Some(d) = days {
            host.push(gauge("httpcheck.tls.cert_remaining", ts, json!({ "http.url": url }), d * 86_400.0));
        }
    }
    out.push((Attrs::new(), host));
    out
}

fn logs(from: i64, seconds: i64, r: &mut Random) -> Vec<(Attrs, Vec<Log>)> {
    let mut out: Vec<(Attrs, Vec<Log>)> = Vec::new();
    for (app, service, rate) in SENDERS {
        let n = (seconds as f64 / 60.0 * wave(from, r) * rate).round() as i64;
        let mut list: Vec<Log> = (0..n).map(|_| log(service, from, seconds, r)).collect();
        list.sort_by_key(|l| l.ts);
        out.push((sender(app, service), list));
    }
    out
}

fn log(service: &str, from: i64, seconds: i64, r: &mut Random) -> Log {
    let ms = (r.next() * r.next() * 400.0) as i64;
    let id = (r.next() * 900.0) as i64 + 100;
    let (severity, body, fields) = if service == "shop-jobs" {
        match r.next() {
            x if x < 0.04 => (13, "the mail provider is slow, trying again in 30 s", json!({ "order": id })),
            _ => (9, "sent the receipt", json!({ "order": id, "ms": ms })),
        }
    } else {
        match r.next() {
            x if x < 0.006 => (
                17,
                "payment provider timed out",
                json!({ "order": id, "attempt": 3, "error": "context deadline exceeded",
                "stack": "checkout.(*Service).Pay\n\tcheckout/service.go:118\ncheckout.(*Handler).Post\n\tcheckout/handler.go:54" }),
            ),
            x if x < 0.026 => (13, "slow request", json!({ "path": format!("/api/orders/{id}"), "ms": ms + 900 })),
            _ => (
                9,
                "request",
                json!({ "method": "GET", "path": *r.pick(&["/", "/api/orders", "/api/items", "/assets/app.js", "/api/session"]), "status": 200, "ms": ms }),
            ),
        }
    };
    let ts = from * NS + (r.next() * seconds as f64 * NS as f64) as i64;
    Log { ts, severity, body: body.into(), attrs: attrs(fields), trace_id: String::new(), span_id: String::new() }
}

async fn write(store: &Store, batch: Batch) -> Result<()> {
    store.write(batch).await.map_err(|_| anyhow!("the store is busy"))?
}

pub async fn start(store: Store) -> Result<()> {
    let mut r = Random(0x9E37_79B9_7F4A_7C15);
    let end = now() / 30 * 30;
    let mut ts = end - HOURS * 3600;
    while ts < end {
        // Coarse history, fine for the last hour, like a look at the real thing.
        let step = if ts < end - 3600 { 120 } else { 30 };
        write(&store, Batch::Metrics(metrics(ts, &mut r))).await?;
        write(&store, Batch::Logs(logs(ts, step, &mut r))).await?;
        ts += step;
    }
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(5)).await;
            let t = now();
            if t % 30 < 5 {
                let _ = write(&store, Batch::Metrics(metrics(t, &mut r))).await;
            }
            let _ = write(&store, Batch::Logs(logs(t - 5, 20, &mut r))).await;
        }
    });
    Ok(())
}
