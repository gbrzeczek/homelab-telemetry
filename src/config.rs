//! Settings: a JSON file with the apps (not secret, kept with the deploy) and environment
//! variables for everything else.

use std::{env, path::PathBuf, str::FromStr};

use anyhow::{Context, Result};
use serde::Deserialize;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct App {
    /// URL slug and the key of all its stored data. Renaming it starts a new history.
    pub id: String,
    pub name: Option<String>,
    /// Compose project names, when they differ from the id.
    #[serde(default)]
    pub projects: Vec<String>,
    /// OpenTelemetry `service.name`s, when they differ from the id.
    #[serde(default)]
    pub services: Vec<String>,
    /// Public hostname, for the link.
    pub host: Option<String>,
    /// GitHub repository, such as `owner/shop`: how far the running commit is behind.
    pub repo: Option<String>,
    /// `main` by default.
    pub branch: Option<String>,
    /// URLs that the Collector checks for this app.
    #[serde(default)]
    pub checks: Vec<String>,
}

impl App {
    pub fn name(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.id)
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct File {
    #[serde(default)]
    pub apps: Vec<App>,
    /// Containers that don't count, by name; a trailing `*` matches the rest.
    #[serde(default)]
    pub ignore_containers: Vec<String>,
    /// Ports that may be open beyond this machine and the tailnet, without an alert.
    #[serde(default)]
    pub expected_ports: Vec<u16>,
}

#[derive(Clone, Debug)]
pub struct Limits {
    pub disk_percent: f64,
    pub memory_percent: f64,
    pub cpu_percent: f64,
    pub container_memory_percent: f64,
    pub cert_days: f64,
    pub error_logs_5m: i64,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub file: File,
    pub db: PathBuf,
    /// Where the Collector delivers OTLP. Keep it off networks that apps share.
    pub ingest_addr: String,
    /// UI and API. No login of its own: put it behind a proxy that has one.
    pub ui_addr: String,
    pub logs_days: i64,
    pub traces_days: i64,
    pub metrics_days: i64,
    pub max_bytes: i64,
    pub ntfy_url: Option<String>,
    pub ntfy_token: Option<String>,
    pub public_url: Option<String>,
    /// Called every minute while telemetry arrives, so that an outside service notices
    /// when this one (or the whole server) is gone.
    pub heartbeat_url: Option<String>,
    /// For the commits of private repositories.
    pub github_token: Option<String>,
    /// The host's /proc, to list its open ports.
    pub host_proc: Option<PathBuf>,
    pub limits: Limits,
}

fn var(name: &str) -> Option<String> {
    env::var(name).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

fn parse<T: FromStr>(name: &str, default: T) -> Result<T> {
    match var(name) {
        Some(v) => v.parse().ok().with_context(|| format!("{name} is not valid: {v}")),
        None => Ok(default),
    }
}

impl Config {
    pub fn from_env() -> Result<Self> {
        let file = match var("TELEMETRY_CONFIG") {
            Some(path) => {
                let text = std::fs::read_to_string(&path).with_context(|| format!("read {path}"))?;
                serde_json::from_str(&text).with_context(|| format!("parse {path}"))?
            }
            None => File::default(),
        };
        Ok(Self {
            file,
            db: var("TELEMETRY_DB").unwrap_or_else(|| "telemetry.db".into()).into(),
            ingest_addr: var("INGEST_ADDR").unwrap_or_else(|| "0.0.0.0:4318".into()),
            ui_addr: var("UI_ADDR").unwrap_or_else(|| "0.0.0.0:8080".into()),
            logs_days: parse("RETENTION_LOGS_DAYS", 30)?,
            traces_days: parse("RETENTION_TRACES_DAYS", 7)?,
            metrics_days: parse("RETENTION_METRICS_DAYS", 365)?,
            max_bytes: (parse("MAX_DB_GB", 10.0)? * (1u64 << 30) as f64) as i64,
            ntfy_url: var("NTFY_URL"),
            ntfy_token: var("NTFY_TOKEN"),
            public_url: var("PUBLIC_URL").map(|u| u.trim_end_matches('/').to_owned()),
            heartbeat_url: var("HEARTBEAT_URL"),
            github_token: var("GITHUB_TOKEN"),
            host_proc: var("HOST_PROC").map(Into::into),
            limits: Limits {
                disk_percent: parse("ALERT_DISK_PERCENT", 85.0)?,
                memory_percent: parse("ALERT_MEMORY_PERCENT", 90.0)?,
                cpu_percent: parse("ALERT_CPU_PERCENT", 90.0)?,
                container_memory_percent: parse("ALERT_CONTAINER_MEMORY_PERCENT", 90.0)?,
                cert_days: parse("ALERT_CERT_DAYS", 14.0)?,
                error_logs_5m: parse("ALERT_ERROR_LOGS_5M", 20)?,
            },
        })
    }

    pub fn app(&self, id: &str) -> Option<&App> {
        self.file.apps.iter().find(|a| a.id == id)
    }

    /// The app that a Compose project belongs to; an unknown project is its own app.
    pub fn app_of_project(&self, project: &str) -> String {
        self.find(project, |a| &a.projects)
    }

    /// The app that an OpenTelemetry service belongs to.
    pub fn app_of_service(&self, service: &str) -> String {
        self.find(service, |a| &a.services)
    }

    pub fn app_of_check(&self, url: &str) -> Option<&App> {
        self.file.apps.iter().find(|a| a.checks.iter().any(|c| c == url))
    }

    fn find(&self, name: &str, list: impl Fn(&App) -> &Vec<String>) -> String {
        let app = self.file.apps.iter().find(|a| a.id == name || list(a).iter().any(|n| n == name));
        app.map_or(name, |a| &a.id).to_owned()
    }

    pub fn ignores_container(&self, name: &str) -> bool {
        self.file.ignore_containers.iter().any(|p| match p.strip_suffix('*') {
            Some(prefix) => name.starts_with(prefix),
            None => name == p,
        })
    }
}
