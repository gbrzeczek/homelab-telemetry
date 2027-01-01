//! Stores the logs, metrics and traces of one server, shows them, and raises alerts.
//! See README.md.

mod alerts;
mod api;
mod config;
mod demo;
mod deploys;
mod logs;
mod mcp;
mod metrics;
mod otlp;
mod ports;
mod reader;
mod schema;
mod status;
mod store;
#[cfg(test)]
mod tests;
mod traces;
mod traffic;

use std::{sync::Arc, time::Duration};

use anyhow::{Context, Result, bail};
use config::Config;
use reader::Reader;
use store::Store;

fn main() -> Result<()> {
    match std::env::args().nth(1).as_deref() {
        None => serve(false),
        Some("demo") => serve(true),
        Some("healthcheck") => healthcheck(),
        Some(other) => bail!("unknown command {other}; use none, demo or healthcheck"),
    }
}

/// For Docker, whose image has no curl.
fn healthcheck() -> Result<()> {
    let addr = std::env::var("UI_ADDR").unwrap_or_else(|_| "0.0.0.0:8080".into());
    let port = addr.rsplit(':').next().unwrap_or("8080");
    alerts::agent().get(format!("http://127.0.0.1:{port}/health")).call()?;
    Ok(())
}

#[tokio::main(worker_threads = 2)]
async fn serve(demo: bool) -> Result<()> {
    let mut cfg = Config::from_env()?;
    if demo {
        demo::configure(&mut cfg)?;
    }
    let cfg = Arc::new(cfg);
    let (store, writer) = Store::start(cfg.clone())?;
    let reader = Reader::open(&cfg.db)?;
    if demo {
        demo::start(store.clone()).await?;
    }
    let versions = deploys::Versions::default();
    let jobs = [
        tokio::spawn(deploys::watch(cfg.clone(), reader.clone(), versions.clone())),
        tokio::spawn(housekeeping(store.clone())),
        tokio::spawn(alerts::run(cfg.clone(), reader.clone(), store.clone())),
    ];

    let bind = async |addr: &str| tokio::net::TcpListener::bind(addr).await.with_context(|| format!("listen on {addr}"));
    let (ingest, ui) = (bind(&cfg.ingest_addr).await?, bind(&cfg.ui_addr).await?);
    println!("OTLP on {}, UI on {}", cfg.ingest_addr, cfg.ui_addr);
    let app = api::App { cfg: cfg.clone(), reader, versions };
    let serve = async {
        tokio::try_join!(
            axum::serve(ingest, api::ingest(store)).with_graceful_shutdown(stop()),
            axum::serve(ui, api::ui(app)).with_graceful_shutdown(stop()),
        )
    };
    tokio::select! {
        r = serve => { r?; }
        // Open connections must not hold up a deploy.
        () = async { stop().await; tokio::time::sleep(Duration::from_secs(5)).await } => {}
    }
    for job in jobs {
        job.abort();
        let _ = job.await;
    }
    // The writer ends, and saves its counters, when the last sender is gone.
    tokio::task::spawn_blocking(move || writer.join()).await?.ok();
    Ok(())
}

async fn stop() {
    use tokio::signal::unix::{SignalKind, signal};
    let mut term = signal(SignalKind::terminate()).expect("signal handler");
    tokio::select! {
        _ = term.recv() => {}
        _ = tokio::signal::ctrl_c() => {}
    }
}

async fn housekeeping(store: Store) {
    let mut every = tokio::time::interval(Duration::from_secs(30));
    let mut round = 0u32;
    loop {
        every.tick().await;
        round += 1;
        let clean = round % 10 == 1;
        let mut more = true;
        while more {
            let result = store
                .run(move |w| {
                    let now = store::now();
                    w.roll_up(now)?;
                    if clean {
                        w.save_totals()?;
                        return w.clean_up(now);
                    }
                    Ok(false)
                })
                .await;
            more = match result {
                Ok(Ok(more)) => more,
                Ok(Err(e)) => {
                    eprintln!("error: housekeeping: {e:#}");
                    false
                }
                Err(_) => false,
            };
        }
    }
}
