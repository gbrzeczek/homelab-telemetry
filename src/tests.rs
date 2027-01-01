//! From OTLP rows to what the API answers, on a real database.

use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
};

use serde_json::{Value, json};

use crate::{
    alerts,
    config::{Config, File},
    deploys, logs, metrics,
    otlp::{Attrs, Kind, Log, Metric, Point, Span},
    status::{self, State},
    store::{Batch, Writer, now},
    traces, traffic,
};

const NS: i64 = 1_000_000_000;
const ID: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

struct Db(Writer, PathBuf);

impl Drop for Db {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.1);
    }
}

fn config(dir: &std::path::Path) -> Config {
    let mut cfg = Config::from_env().unwrap();
    cfg.db = dir.join("test.db");
    cfg.file = serde_json::from_value::<File>(json!({
        "apps": [{ "id": "shop", "projects": ["shop-prod"], "services": ["shop-api"], "host": "shop.dev", "checks": ["http://shop/health"] }],
        "ignore_containers": ["sandbox_*"],
    }))
    .unwrap();
    cfg
}

fn open() -> Db {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!("ht-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    std::fs::create_dir_all(&dir).unwrap();
    Db(Writer::open(Arc::new(config(&dir))).unwrap(), dir)
}

fn attrs(v: Value) -> Attrs {
    v.as_object().unwrap().clone()
}

fn log(ts: i64, severity: i32, body: &str, fields: Value) -> Log {
    Log { ts: ts * NS, severity, body: body.into(), attrs: attrs(fields), trace_id: String::new(), span_id: String::new() }
}

fn metric(name: &str, kind: Kind, labels: Value, ts: i64, v: f64) -> Metric {
    let cumulative = kind != Kind::Gauge;
    Metric {
        name: name.into(),
        unit: String::new(),
        kind,
        cumulative,
        attrs: attrs(labels),
        bounds: vec![],
        point: Point { ts: ts * NS, count: 1.0, sum: v, ..Point::default() },
    }
}

fn container(id: &str, name: &str) -> Attrs {
    attrs(json!({
        "container.id": id, "container.name": name, "container.image.name": "shop:1",
        "container.label.com.docker.compose.project": "shop-prod", "container.label.com.docker.compose.service": "api",
    }))
}

impl Db {
    fn logs(&mut self, resource: Value, list: Vec<Log>) {
        self.0.write(Batch::Logs(vec![(attrs(resource), list)])).unwrap();
    }
    fn metrics(&mut self, resource: Attrs, list: Vec<Metric>) {
        self.0.write(Batch::Metrics(vec![(resource, list)])).unwrap();
    }
    fn find(&self, f: Value) -> Vec<String> {
        let found = logs::search(&self.0.db, &serde_json::from_value(f).unwrap()).unwrap();
        found["entries"].as_array().unwrap().iter().map(|e| e["body"].as_str().unwrap().to_owned()).collect()
    }
    fn chart(&self, q: Value) -> Value {
        metrics::query(&self.0.db, &serde_json::from_value(q).unwrap(), now()).unwrap()
    }
}

#[test]
fn logs_belong_to_the_app_of_their_service() {
    let (mut db, t) = (open(), now());
    db.logs(json!({ "service.name": "shop-api", "service.version": "1" }), vec![log(t, 9, "known", json!({}))]);
    db.logs(json!({ "service.name": "other" }), vec![log(t, 9, "its own app", json!({}))]);
    assert_eq!(db.find(json!({ "app": "shop", "service": "shop-api" })), ["known"]);
    assert_eq!(db.find(json!({ "app": "other" })), ["its own app"]);
}

#[test]
fn ignored_containers_leave_nothing() {
    let (mut db, t) = (open(), now());
    db.metrics(container(ID, "sandbox_1"), vec![metric("container.uptime", Kind::Gauge, json!({}), t, 1.0)]);
    assert!(status::apps(&db.0.db, &db.0.cfg, t).unwrap().iter().all(|a| a.containers.is_empty()));
    assert_eq!(db.chart(json!({ "name": "container.uptime" }))["lines"], json!([]));
}

#[test]
fn cpu_use_comes_from_cpu_time() {
    let (mut db, t) = (open(), now());
    for (at, seconds) in [(-60, 500.0), (-30, 515.0), (0, 575.0)] {
        db.metrics(container(ID, "api"), vec![metric("container.cpu.usage.total", Kind::Counter, json!({}), t + at, seconds * 1e9)]);
    }
    // 15 s and then 60 s of work in 30 s: half a core, then two.
    let c = db.chart(json!({ "name": "container.cpu.percent", "from": t - 300, "to": t + 30, "points": 500 }));
    let values: Vec<f64> = c["lines"][0]["points"].as_array().unwrap().iter().map(|p| p[1].as_f64().unwrap()).collect();
    assert_eq!(values, [50.0, 200.0], "{c}");
    let app = status::apps(&db.0.db, &db.0.cfg, t).unwrap().remove(0);
    assert_eq!(app.containers[0].cpu, Some(200.0));
}

#[test]
fn search() {
    let (mut db, t) = (open(), now());
    db.logs(
        json!({ "service.name": "shop-api" }),
        vec![
            log(t - 30, 9, "request served", json!({ "status": 200 })),
            log(t - 20, 17, "payment timed out", json!({ "status": 502 })),
            log(t - 10, 13, "payment is slow", json!({})),
        ],
    );
    assert_eq!(db.find(json!({ "q": "paym" })), ["payment is slow", "payment timed out"]);
    assert_eq!(db.find(json!({ "q": "payment -slow" })), ["payment timed out"]);
    assert_eq!(db.find(json!({ "q": "\"timed out\"" })), ["payment timed out"]);
    assert_eq!(db.find(json!({ "q": "status=200" })), ["request served"]);
    assert_eq!(db.find(json!({ "level": "warn", "app": "shop" })).len(), 2);
    assert_eq!(db.find(json!({ "q": "\"unclosed ( AND * NEAR" })).len(), 0);
    assert_eq!(db.find(json!({ "q": "-- %% ''" })).len(), 3);

    let page = logs::search(&db.0.db, &serde_json::from_value(json!({ "limit": 2 })).unwrap()).unwrap();
    assert_eq!(db.find(json!({ "before": page["next"] })), ["request served"]);
    let volume = logs::volume(&db.0.db, &serde_json::from_value(json!({ "from": t - 600, "to": t + 1 })).unwrap(), t).unwrap();
    let total: i64 =
        volume["rows"].as_array().unwrap().iter().flat_map(|r| r.as_array().unwrap()[1..].iter().map(|n| n.as_i64().unwrap())).sum();
    assert_eq!(total, 3);

    db.0.db.execute("DELETE FROM logs WHERE severity = 17", []).unwrap();
    assert_eq!(db.find(json!({ "q": "paym" })), ["payment is slow"]);
}

#[test]
fn counters_store_the_increase() {
    let (mut db, t) = (open(), now() / 300 * 300 - 1200);
    // 100 is where it stood before; then +5, a repeat, +3, a restart that counted to 2.
    for (at, v) in [(0, 100.0), (30, 105.0), (30, 105.0), (60, 108.0), (90, 2.0)] {
        db.metrics(container(ID, "a"), vec![metric("hits", Kind::Counter, json!({}), t + at, v)]);
    }
    let sum = |db: &Db, table: &str| db.0.db.query_row(&format!("SELECT sum(sum) FROM {table}"), [], |r| r.get::<_, f64>(0)).unwrap();
    assert_eq!(sum(&db, "points"), 10.0);
    db.0.roll_up(now()).unwrap();
    assert_eq!(sum(&db, "points_5m"), 10.0);
    // A late delivery corrects the window.
    db.metrics(container(ID, "a"), vec![metric("hits", Kind::Counter, json!({}), t + 120, 6.0)]);
    db.0.roll_up(now()).unwrap();
    assert_eq!(sum(&db, "points_5m"), 14.0);

    // It carries on from the saved total after a restart of this program.
    db.0.save_totals().unwrap();
    let cfg = db.0.cfg.clone();
    db.0 = Writer::open(cfg).unwrap();
    db.metrics(container(ID, "a"), vec![metric("hits", Kind::Counter, json!({}), t + 150, 7.0)]);
    assert_eq!(sum(&db, "points"), 15.0);
    db.0.roll_up(now()).unwrap();

    for (from, points) in [(t, 120), (now() - 86_400, 120)] {
        let c = db.chart(json!({ "name": "hits", "app": "shop", "agg": "total", "from": from, "points": points }));
        let total: f64 = c["lines"][0]["points"].as_array().unwrap().iter().map(|p| p[1].as_f64().unwrap()).sum();
        assert_eq!(total, 15.0, "{c}");
    }
}

#[test]
fn histograms_give_percentiles() {
    let (mut db, t) = (open(), now() - 120);
    for (i, buckets) in [vec![0.0, 0.0, 0.0], vec![90.0, 10.0, 0.0]].into_iter().enumerate() {
        let mut m = metric("latency", Kind::Histogram, json!({}), t + 30 * i as i64, 0.0);
        m.bounds = vec![10.0, 100.0];
        m.point.count = buckets.iter().sum();
        m.point.sum = m.point.count * 9.0;
        m.point.buckets = buckets;
        db.metrics(attrs(json!({ "service.name": "shop-api" })), vec![m]);
    }
    let c = db.chart(json!({ "name": "latency", "agg": "p95", "from": t - 600, "points": 10 }));
    assert_eq!(c["lines"][0]["points"][0][1], 55.0, "{c}");
    assert!(metrics::query(&db.0.db, &serde_json::from_value(json!({ "name": "latency", "agg": "sum" })).unwrap(), now()).is_err());
}

fn span(id: &str, parent: &str, name: &str, kind: i32, start: i64, ms: i64) -> Span {
    Span {
        trace_id: "0af7651916cd43dd8448eb211c80319c".into(),
        span_id: id.into(),
        parent_id: parent.into(),
        name: name.into(),
        kind,
        start,
        duration: ms * 1_000_000,
        attrs: attrs(json!({ "http.response.status_code": 200 })),
        ..Span::default()
    }
}

#[test]
fn traces() {
    let (mut db, t) = (open(), now() * NS);
    let spans = || {
        let mut failed = span("c", "b", "GET /thumb", 2, t + 2, 20);
        failed.error = true;
        // Some senders write numbers as text.
        failed.attrs = attrs(json!({ "http.response.status_code": "503" }));
        vec![
            (
                attrs(json!({ "service.name": "shop-api" })),
                vec![span("a", "", "GET /orders", 2, t, 50), span("b", "a", "GET", 3, t + 1, 30)],
            ),
            (attrs(json!({ "service.name": "photos" })), vec![failed]),
        ]
    };
    db.0.write(Batch::Spans(spans())).unwrap();
    // The Collector may deliver twice.
    db.0.write(Batch::Spans(spans())).unwrap();
    let mut entry = log(now(), 9, "inside", json!({}));
    entry.trace_id = "0af7651916cd43dd8448eb211c80319c".into();
    db.logs(json!({ "service.name": "shop-api" }), vec![entry]);

    let find = |f: Value| {
        let found = traces::search(&db.0.db, &serde_json::from_value(f).unwrap()).unwrap();
        found["traces"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_owned()).collect::<Vec<_>>()
    };
    // Where requests enter a service, not every step.
    assert_eq!(find(json!({})), ["GET /thumb", "GET /orders"]);
    assert_eq!(find(json!({ "sort": "slow" })), ["GET /orders", "GET /thumb"]);
    assert_eq!(find(json!({ "app": "shop" })), ["GET /orders"]);
    assert_eq!(find(json!({ "errors": true })), ["GET /thumb"]);
    assert_eq!(find(json!({ "min_ms": 40 })), ["GET /orders"]);
    assert_eq!(find(json!({ "q": "ORD http.response.status_code=200" })), ["GET /orders"]);
    assert_eq!(find(json!({ "q": "http.response.status_code=500" })).len(), 0);

    let found = traces::search(&db.0.db, &serde_json::from_value(json!({ "errors": true })).unwrap()).unwrap();
    assert_eq!(found["traces"][0]["status"], 503);
    let one = traces::one(&db.0.db, "0af7651916cd43dd8448eb211c80319c").unwrap();
    assert_eq!((one["spans"].as_array().unwrap().len(), one["logs"][0]["body"].as_str()), (3, Some("inside")));
    assert!(traces::one(&db.0.db, "").is_err());
    let ops = traces::operations(&db.0.db, "shop", now() - 60).unwrap();
    assert_eq!((ops.len(), ops[0].count, ops[0].p95), (1, 1, 50.0));
    let mut failures = traces::failures(&db.0.db, now() - 60).unwrap();
    failures.sort();
    assert_eq!(failures, [("photos".to_owned(), 1, 1), ("shop".to_owned(), 1, 0)]);
}

#[test]
fn traffic_counts_a_request_once_and_flags_probes() {
    let (mut db, t) = (open(), now());
    let request = |id: &str, parent: &str, path: &str, status: i64, client: &str| {
        let mut s = span(id, parent, "GET", 2, (t - 30) * NS, 5);
        s.attrs =
            attrs(json!({ "url.path": path, "http.response.status_code": status, "client.address": client, "server.address": "shop.dev" }));
        s
    };
    db.0.write(Batch::Spans(vec![
        (
            attrs(json!({ "service.name": "proxy" })),
            vec![
                request("a", "", "/", 200, "100.64.0.9"),
                request("c", "", "/.env", 404, "100.64.0.9"),
                request("d", "", "/api", 500, "8.8.8.8"),
            ],
        ),
        // The app behind the proxy, for the first request.
        (attrs(json!({ "service.name": "shop-api" })), vec![request("b", "a", "/", 200, "172.18.0.2")]),
    ]))
    .unwrap();
    let found = traffic::summary(&db.0.db, &db.0.cfg, t - 600, t).unwrap();
    assert_eq!((found.requests, found.sites.len()), (3, 1));
    let site = &found.sites[0];
    assert_eq!((site.app.as_str(), site.requests, site.refused, site.failed), ("shop", 3, 1, 1));
    let c = &found.clients[0];
    assert_eq!((c.address.as_str(), c.private, c.requests, c.flags.len()), ("100.64.0.9", true, 2, 1));
    assert_eq!(found.failing.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["/api", "/.env"]);
    let keys: Vec<_> = alerts::evaluate(&db.0.db, &db.0.cfg, t).unwrap().into_iter().map(|a| a.key).collect();
    assert_eq!(keys, ["client:100.64.0.9"]);
}

#[test]
fn deploys_are_containers_with_another_image() {
    let (mut db, t) = (open(), now());
    let mut run = |id: &str, service: &str, image: &str, ts: i64| {
        let mut c = container(&id.repeat(64), service);
        c["container.image.name"] = json!(image);
        c["container.label.com.docker.compose.service"] = json!(service);
        db.metrics(c, vec![metric("container.uptime", Kind::Gauge, json!({}), ts, 1.0)]);
    };
    run("a", "api", "ghcr.io/x/shop:1", t - 5000);
    run("b", "jobs", "ghcr.io/x/shop:1", t - 5000);
    run("c", "api", "ghcr.io/x/shop:1", t - 4000); // only created again
    run("d", "api", "ghcr.io/x/shop:2", t - 300);
    run("e", "jobs", "ghcr.io/x/shop:2", t - 270);
    let found = deploys::list(&db.0.db, Some("shop"), 10).unwrap();
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!((found[0].from.as_str(), found[0].to.as_str(), found[0].services.len(), found[0].time), ("1", "2", 2, t - 300));
}

fn check(t: i64, code: i64) -> Vec<Metric> {
    ["2xx", "5xx"]
        .into_iter()
        .map(|class| {
            let hit = class.starts_with(&code.to_string()[..1]);
            let mut l = json!({ "http.url": "http://shop/health", "http.status_class": class });
            if hit {
                l["http.status_code"] = json!(code);
            }
            metric("httpcheck.status", Kind::Gauge, l, t, f64::from(u8::from(hit)))
        })
        .collect()
}

#[test]
fn a_failing_check_raises_one_alert_and_ends_it() {
    let (mut db, t) = (open(), now());
    let state = |db: &Db| status::apps(&db.0.db, &db.0.cfg, t).unwrap().into_iter().find(|a| a.id == "shop").unwrap();
    assert_eq!(state(&db).state, State::Unknown);
    db.metrics(Attrs::new(), check(t - 130, 200));
    db.metrics(Attrs::new(), check(t - 100, 503));
    db.metrics(Attrs::new(), check(t - 10, 503));
    let app = state(&db);
    assert_eq!((app.state, app.reasons), (State::Down, vec!["shop/health answers with 503".to_owned()]));

    let round = |db: &mut Db| {
        let found = alerts::evaluate(&db.0.db, &db.0.cfg.clone(), t).unwrap();
        let (started, ended) = alerts::apply(&mut db.0.db, found, t).unwrap();
        (started.len(), ended.len())
    };
    assert_eq!(round(&mut db), (1, 0));
    assert_eq!(round(&mut db), (0, 0));
    db.metrics(Attrs::new(), check(t, 200));
    assert_eq!(state(&db).state, State::Ok);
    assert_eq!(round(&mut db), (0, 1));
}

#[test]
fn a_lost_container_is_noticed_but_a_replaced_one_is_not() {
    let (mut db, t) = (open(), now());
    let other = "b".repeat(64);
    let mut db_container = container(&other, "db");
    db_container["container.label.com.docker.compose.service"] = json!("db");
    let up = |ts| vec![metric("container.uptime", Kind::Gauge, json!({}), ts, 1.0)];
    for ts in [t - 2000, t - 300] {
        db.metrics(container(ID, "api"), up(ts));
    }
    for ts in [t - 2000, t] {
        db.metrics(db_container.clone(), up(ts));
    }
    let keys = |db: &Db| alerts::evaluate(&db.0.db, &db.0.cfg, t).unwrap().into_iter().map(|a| a.key).collect::<Vec<_>>();
    assert_eq!(keys(&db), ["missing:shop/api"]);
    db.metrics(container(&"c".repeat(64), "api"), up(t));
    assert!(keys(&db).is_empty());
}

#[test]
fn old_data_goes() {
    let (mut db, t) = (open(), now());
    db.logs(
        json!({ "service.name": "x" }),
        vec![log(t - 29 * 86_400, 9, "old", json!({})), log(t, 9, "new", json!({})), log(t - 31 * 86_400, 9, "refused", json!({}))],
    );
    assert_eq!(db.find(json!({})), ["new", "old"]);
    db.0.clean_up(t + 2 * 86_400).unwrap();
    assert_eq!(db.find(json!({})), ["new"]);
    // Over the size limit the oldest logs go, whatever their age.
    let mut cfg = (*db.0.cfg).clone();
    cfg.max_bytes = 1;
    db.0.cfg = Arc::new(cfg);
    assert!(db.0.clean_up(t).unwrap());
    assert!(!db.0.clean_up(t).unwrap());
    assert!(db.find(json!({})).is_empty());
}
