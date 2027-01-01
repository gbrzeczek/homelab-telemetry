//! `homelab-telemetry demo`: a made-up server, to work on the UI without one.

use std::{f64::consts::TAU, time::Duration};

use anyhow::{Result, anyhow};
use serde_json::{Value, json};

use crate::{
    config::{self, Config},
    otlp::{Attrs, Kind, Log, Metric, Point, Span},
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

fn container(app: &str, service: &str, ts: i64) -> Attrs {
    // The shop was deployed five hours ago.
    let new = app == "shop" && service != "db" && ts > now() - 5 * 3600;
    let id: String = format!("{new}{app}{service}").bytes().cycle().take(32).map(|b| format!("{b:02x}")).collect();
    let commit = if new { "9b1d0e7c2a4f6b8d0c1e3f5a7b9d1c3e5f7a9b0c" } else { "3f2a9c1e5b7d4f60a1b2c3d4e5f60718293a4b5c" };
    attrs(json!({
        "container.id": id,
        "container.name": format!("{app}-{service}-1"),
        "container.image.name": if service == "db" { "postgres:18.7-alpine".into() } else { format!("ghcr.io/example/{app}:{commit}") },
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
            out.push((container(app, service, ts), list));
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

const BOUNDS: [f64; 10] = [0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0];

impl Random {
    fn id(&mut self, digits: usize) -> String {
        (0..digits).map(|_| char::from_digit((self.next() * 16.0) as u32, 16).unwrap_or('0')).collect()
    }
}

/// Requests through the shop, which asks its database, the payment provider and the photos app;
/// with what they log, and the metrics an SDK would send.
fn requests(from: i64, seconds: i64, r: &mut Random) -> Vec<Batch> {
    let routes = ["GET /api/orders", "GET /api/items", "POST /api/checkout", "GET /api/orders/{id}"];
    let n = (seconds as f64 / 60.0 * wave(from, r) * 2.5 + r.next()) as i64;
    let (mut shop, mut photos, mut logs) = (Vec::new(), Vec::new(), Vec::new());
    let mut buckets = vec![0.0; BOUNDS.len() + 1];
    let mut total = 0.0;
    for _ in 0..n {
        let route = *r.pick(&routes);
        let trace = r.id(32);
        let start = from * NS + (r.next() * seconds as f64 * NS as f64) as i64;
        let ms = |v: f64| (v * 1e6) as i64;
        let mut at = start + ms(0.4);
        let client = *r.pick(&["203.0.113.7", "203.0.113.90", "198.51.100.23", "100.100.4.2"]);
        let root = r.id(16);
        let (ids, x, y) = ([r.id(16), r.id(16), r.id(16)], r.next(), r.next());
        let [first, second, third] = ids;
        let mut child = |id: String, name: &str, kind: i32, took: f64, a: Value| {
            let s = Span {
                trace_id: trace.clone(),
                span_id: id,
                parent_id: root.clone(),
                name: name.into(),
                kind,
                start: at,
                duration: ms(took),
                attrs: attrs(a),
                ..Span::default()
            };
            at += ms(took + 0.3);
            s
        };
        let mut spans = vec![child(
            first,
            "SELECT sessions",
            3,
            1.0 + 2.0 * x,
            json!({ "db.system.name": "postgresql", "db.query.text": "SELECT user_id FROM sessions WHERE token = $1" }),
        )];
        let mut failed = false;
        if route == "POST /api/checkout" {
            failed = r.next() < 0.06;
            let took = if failed { 3000.0 } else { 90.0 + 300.0 * r.next() };
            let mut pay = child(second, "POST", 3, took, json!({ "server.address": "pay.example.com", "http.request.method": "POST" }));
            if failed {
                (pay.error, pay.message) = (true, "context deadline exceeded".into());
                pay.events.push(json!({ "ts": (pay.start + pay.duration).to_string(), "name": "exception", "attrs": { "exception.message": "context deadline exceeded" } }));
                logs.push(Log {
                    ts: pay.start + pay.duration,
                    severity: 17,
                    body: "payment provider timed out".into(),
                    attrs: attrs(json!({ "attempt": 1 })),
                    trace_id: trace.clone(),
                    span_id: pay.span_id.clone(),
                });
            }
            spans.push(pay);
        } else {
            spans.push(child(second, "SELECT orders", 3, 2.0 + 30.0 * x * y, json!({ "db.system.name": "postgresql", "db.query.text": "SELECT * FROM orders WHERE user_id = $1 ORDER BY created_at DESC LIMIT 50" })));
        }
        if route == "GET /api/items" {
            let call = child(third, "GET", 3, 12.0 + 40.0 * y, json!({ "server.address": "photos", "http.request.method": "GET" }));
            photos.push(Span {
                trace_id: trace.clone(),
                span_id: r.id(16),
                parent_id: call.span_id.clone(),
                name: "GET /thumbs".into(),
                kind: 2,
                start: call.start + ms(0.8),
                duration: call.duration - ms(1.5),
                attrs: attrs(json!({ "http.route": "/thumbs", "http.response.status_code": 200 })),
                ..Span::default()
            });
            spans.push(call);
        }
        let end = at + ms(0.5);
        let (method, path) = route.split_once(' ').unwrap_or(("GET", route));
        shop.push(Span {
            trace_id: trace.clone(),
            span_id: root.clone(),
            name: route.into(),
            kind: 2,
            start,
            duration: end - start,
            error: failed,
            attrs: attrs(
                json!({ "http.request.method": method, "http.route": path, "http.response.status_code": if failed { 502 } else { 200 }, "client.address": client, "user_agent.original": "Mozilla/5.0 (demo)", "server.address": "shop.example.com" }),
            ),
            ..Span::default()
        });
        logs.push(Log {
            ts: end,
            severity: 9,
            body: "request".into(),
            attrs: attrs(json!({ "route": route, "ms": (end - start) / 1_000_000 })),
            trace_id: trace,
            span_id: root,
        });
        shop.append(&mut spans);
        let s = (end - start) as f64 / 1e9;
        total += s;
        buckets[BOUNDS.iter().position(|b| s <= *b).unwrap_or(BOUNDS.len())] += 1.0;
    }
    // Once in a while somebody tries the door.
    if r.next() < 0.03 {
        for path in ["/.env", "/wp-login.php", "/.git/config"] {
            shop.push(Span {
                trace_id: r.id(32),
                span_id: r.id(16),
                name: "GET".into(),
                kind: 2,
                start: from * NS,
                duration: 300_000,
                attrs: attrs(json!({ "url.path": path, "http.response.status_code": 404, "client.address": "192.0.2.66", "user_agent.original": "python-requests/2.32" })),
                ..Span::default()
            });
        }
    }
    let point = Point { ts: from * NS, count: n as f64, sum: total, buckets, ..Point::default() };
    let metric = Metric {
        name: "http.server.request.duration".into(),
        unit: "s".into(),
        kind: Kind::Histogram,
        cumulative: false,
        attrs: attrs(json!({ "http.request.method": "GET" })),
        bounds: BOUNDS.to_vec(),
        point,
    };
    vec![
        Batch::Spans(vec![(sender("shop", "shop-api"), shop), (sender("photos", "photos"), photos)]),
        Batch::Logs(vec![(sender("shop", "shop-api"), logs)]),
        Batch::Metrics(vec![(sender("shop", "shop-api"), vec![metric])]),
    ]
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
        for batch in requests(ts, step, &mut r) {
            write(&store, batch).await?;
        }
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
            for batch in requests(t - 5, 20, &mut r) {
                let _ = write(&store, batch).await;
            }
        }
    });
    Ok(())
}
