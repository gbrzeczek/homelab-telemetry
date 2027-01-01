//! HTTP: OTLP in on one port, the UI and its API on the other.

use std::sync::Arc;

use anyhow::{Result, anyhow};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, Uri, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use opentelemetry_proto::tonic::collector::{
    logs::v1::ExportLogsServiceRequest, metrics::v1::ExportMetricsServiceRequest, trace::v1::ExportTraceServiceRequest,
};
use prost::Message;
use rust_embed::RustEmbed;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use tower_http::{compression::CompressionLayer, decompression::RequestDecompressionLayer, set_header::SetResponseHeaderLayer};

use crate::{
    alerts,
    config::Config,
    deploys, logs, mcp, metrics, otlp, ports,
    reader::Reader,
    status,
    store::{Batch, Store, now, now_ns},
    traces, traffic,
};

#[derive(Clone)]
pub struct App {
    pub cfg: Arc<Config>,
    pub reader: Reader,
    pub versions: deploys::Versions,
}

pub struct Error(anyhow::Error);

impl<E: Into<anyhow::Error>> From<E> for Error {
    fn from(e: E) -> Self {
        Self(e.into())
    }
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        (StatusCode::BAD_REQUEST, Json(json!({ "error": format!("{:#}", self.0) }))).into_response()
    }
}

type Answer = Result<Json<Value>, Error>;

// --- OTLP in -----------------------------------------------------------------------------

pub fn ingest(store: Store) -> Router {
    Router::new()
        .route(
            "/v1/logs",
            post(|s: State<Store>, h: HeaderMap, b: Bytes| {
                receive(s, h, b, |r: ExportLogsServiceRequest| Batch::Logs(otlp::logs(r, now_ns())))
            }),
        )
        .route(
            "/v1/metrics",
            post(|s: State<Store>, h: HeaderMap, b: Bytes| {
                receive(s, h, b, |r: ExportMetricsServiceRequest| Batch::Metrics(otlp::metrics(r)))
            }),
        )
        .route(
            "/v1/traces",
            post(|s: State<Store>, h: HeaderMap, b: Bytes| receive(s, h, b, |r: ExportTraceServiceRequest| Batch::Spans(otlp::spans(r)))),
        )
        .layer(DefaultBodyLimit::max(32 << 20))
        .layer(RequestDecompressionLayer::new())
        .with_state(store)
}

/// Answers once the data is stored. 503 makes the Collector keep it and try again.
async fn receive<T: Message + Default + DeserializeOwned>(
    State(store): State<Store>,
    headers: HeaderMap,
    body: Bytes,
    batch: impl FnOnce(T) -> Batch,
) -> Response {
    let kind = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("");
    let is_json = kind.starts_with("application/json");
    let request =
        if is_json { serde_json::from_slice(&body).map_err(|e| e.to_string()) } else { T::decode(body).map_err(|e| e.to_string()) };
    let request = match request {
        Ok(r) => r,
        Err(e) => return (StatusCode::BAD_REQUEST, format!("not OTLP: {e}")).into_response(),
    };
    match store.write(batch(request)).await {
        // An empty message: everything was accepted.
        Ok(Ok(())) if is_json => Json(json!({})).into_response(),
        Ok(Ok(())) => ([(header::CONTENT_TYPE, "application/x-protobuf")], Vec::<u8>::new()).into_response(),
        Ok(Err(e)) => {
            eprintln!("error: store: {e:#}");
            StatusCode::SERVICE_UNAVAILABLE.into_response()
        }
        Err(_) => (StatusCode::SERVICE_UNAVAILABLE, [(header::RETRY_AFTER, "2")]).into_response(),
    }
}

// --- UI and API --------------------------------------------------------------------------

pub fn ui(app: App) -> Router {
    let header = |name, value| SetResponseHeaderLayer::if_not_present(name, HeaderValue::from_static(value));
    Router::new()
        .route("/api/overview", get(overview))
        .route("/api/apps/{id}", get(app_page))
        .route("/api/logs", get(log_search))
        .route("/api/logs/volume", get(log_volume))
        .route("/api/traces", get(trace_list))
        .route("/api/traces/{id}", get(trace_page))
        .route("/api/metrics", get(metric_catalog))
        .route("/api/metrics/query", get(metric_query))
        .route("/api/traffic", get(traffic_page))
        .route("/api/alerts", get(alert_list))
        .route("/api/{*rest}", get(async || StatusCode::NOT_FOUND))
        .route("/health", get(health))
        .route("/mcp", post(mcp::handle))
        .fallback(asset)
        .layer(CompressionLayer::new())
        .layer(header(
            header::CONTENT_SECURITY_POLICY,
            "default-src 'self'; style-src 'self' 'unsafe-inline'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'",
        ))
        .layer(header(header::X_CONTENT_TYPE_OPTIONS, "nosniff"))
        .layer(header(header::REFERRER_POLICY, "same-origin"))
        .with_state(app)
}

#[derive(RustEmbed)]
#[folder = "web/dist"]
struct Assets;

async fn asset(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    // Every other path is a page of the single-page app.
    let (path, file) = match Assets::get(path) {
        Some(f) => (path, f),
        None if path.starts_with("assets/") => return StatusCode::NOT_FOUND.into_response(),
        None => match Assets::get("index.html") {
            Some(f) => ("index.html", f),
            None => return (StatusCode::NOT_FOUND, "The UI is not built: run `npm run build` in web/").into_response(),
        },
    };
    let cache = if path.starts_with("assets/") { "public, max-age=31536000, immutable" } else { "no-cache" };
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    ([(header::CONTENT_TYPE, mime.as_ref()), (header::CACHE_CONTROL, cache)], file.data).into_response()
}

/// Fine as long as the database answers.
async fn health(State(app): State<App>) -> Response {
    match app.reader.run(|db| Ok(db.query_row("SELECT 1", [], |_| Ok(()))?)).await {
        Ok(()) => "ok".into_response(),
        Err(e) => (StatusCode::SERVICE_UNAVAILABLE, e.to_string()).into_response(),
    }
}

async fn overview(State(app): State<App>) -> Answer {
    let cfg = app.cfg.clone();
    let now = now();
    let body = app.reader.run(move |db| {
        Ok(json!({
            "now": now,
            "last_report": status::last_report(db)?,
            "host": status::host(db, now)?,
            "apps": status::apps(db, &cfg, now)?,
            "alerts": alerts::list(db, None, 20)?,
            "deploys": deploys::list(db, None, 5)?,
        }))
    });
    Ok(Json(body.await?))
}

async fn app_page(State(app): State<App>, Path(id): Path<String>) -> Answer {
    let cfg = app.cfg.clone();
    let now = now();
    let behind = app.versions.lock().unwrap().get(&id).cloned();
    let body = app.reader.run(move |db| {
        let found = status::apps(db, &cfg, now)?.into_iter().find(|a| a.id == id);
        let found = found.ok_or_else(|| anyhow!("There is no app {id}."))?;
        let mut uptime = serde_json::Map::new();
        for (name, days) in [("day", 1), ("month", 30)] {
            let share: Option<f64> = db.query_row(
                "SELECT sum(p.sum) / sum(p.count) * 100 FROM series s CROSS JOIN points_5m p ON p.series = s.id AND p.ts >= ? WHERE s.name = 'check.up' AND s.app = ?",
                (now - days * 86_400, &id),
                |r| r.get(0),
            )?;
            uptime.insert(name.into(), share.into());
        }
        Ok(json!({
            "app": found,
            "uptime": uptime,
            "problems": logs::problems(db, &id, now - 86_400)?,
            "operations": traces::operations(db, &id, now - 86_400)?,
            "metrics": metrics::names(db, &id)?,
            "alerts": alerts::list(db, Some(&id), 10)?,
            "deploys": deploys::list(db, Some(&id), 20)?,
            "behind": behind,
        }))
    });
    Ok(Json(body.await?))
}

async fn log_search(State(app): State<App>, Query(f): Query<logs::Filter>) -> Answer {
    Ok(Json(app.reader.run(move |db| logs::search(db, &f)).await?))
}

async fn log_volume(State(app): State<App>, Query(f): Query<logs::Filter>) -> Answer {
    Ok(Json(app.reader.run(move |db| logs::volume(db, &f, now())).await?))
}

async fn trace_list(State(app): State<App>, Query(f): Query<traces::Filter>) -> Answer {
    Ok(Json(app.reader.run(move |db| traces::search(db, &f)).await?))
}

async fn trace_page(State(app): State<App>, Path(id): Path<String>) -> Answer {
    Ok(Json(app.reader.run(move |db| traces::one(db, &id)).await?))
}

async fn metric_catalog(State(app): State<App>) -> Answer {
    Ok(Json(app.reader.run(metrics::catalog).await?))
}

async fn metric_query(State(app): State<App>, Query(q): Query<metrics::Query>) -> Answer {
    Ok(Json(app.reader.run(move |db| metrics::query(db, &q, now())).await?))
}

#[derive(Deserialize)]
struct Range {
    from: Option<i64>,
    to: Option<i64>,
}

async fn traffic_page(State(app): State<App>, Query(r): Query<Range>) -> Answer {
    let cfg = app.cfg.clone();
    let body = app.reader.run(move |db| {
        let to = r.to.unwrap_or_else(now);
        let found = traffic::summary(db, &cfg, r.from.unwrap_or(to - 86_400), to)?;
        let ports = cfg.host_proc.as_deref().map(ports::read);
        Ok(json!({ "traffic": found, "ports": ports, "expected_ports": cfg.file.expected_ports }))
    });
    Ok(Json(body.await?))
}

#[derive(Deserialize)]
struct AlertQuery {
    app: Option<String>,
}

async fn alert_list(State(app): State<App>, Query(q): Query<AlertQuery>) -> Answer {
    let list = app.reader.run(move |db| alerts::list(db, q.app.as_deref(), 200)).await?;
    let rules: Vec<_> = alerts::RULES.iter().map(|(name, text)| json!({ "name": name, "text": text })).collect();
    Ok(Json(json!({ "alerts": list, "rules": rules, "notify": app.cfg.ntfy_url.is_some() })))
}
