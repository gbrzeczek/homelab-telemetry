//! Deploys, seen as containers that come back with another image, and how far the running
//! version is behind the repository.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::Result;
use rusqlite::{Connection, params};
use serde::Serialize;
use serde_json::Value;

use crate::{config::Config, reader::Reader};

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Deploy {
    pub app: String,
    pub services: Vec<String>,
    /// Image tags.
    pub from: String,
    pub to: String,
    pub time: i64,
}

/// The tag of an image; a commit for everything that our workflows build.
pub fn tag(image: &str) -> &str {
    let image = image.split('@').next().unwrap_or(image);
    image.rsplit('/').next().and_then(|n| n.split_once(':')).map_or("latest", |(_, tag)| tag)
}

fn is_commit(tag: &str) -> bool {
    tag.len() == 40 && tag.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Newest first. Services that change together are one deploy.
pub fn list(db: &Connection, app: Option<&str>, limit: usize) -> Result<Vec<Deploy>> {
    let mut stmt = db.prepare_cached(
        "SELECT app, service, image, first_seen FROM containers WHERE ?1 IS NULL OR app = ?1 ORDER BY first_seen, service",
    )?;
    let mut rows = stmt.query(params![app])?;
    let mut running: HashMap<(String, String), String> = HashMap::new();
    let mut out: Vec<Deploy> = Vec::new();
    while let Some(r) = rows.next()? {
        let (app, service, image, time): (String, String, String, i64) = (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?);
        let Some(before) = running.insert((app.clone(), service.clone()), image.clone()) else { continue };
        if before == image {
            continue;
        }
        let (from, to) = (tag(&before), tag(&image));
        match out.iter_mut().rev().take(10).find(|d| d.app == app && d.to == to && time - d.time < 600) {
            Some(d) => d.services.push(service),
            None => out.push(Deploy { app, services: vec![service], from: from.into(), to: to.into(), time }),
        }
    }
    out.reverse();
    out.truncate(limit);
    Ok(out)
}

/// What GitHub says about the version that an app runs.
#[derive(Clone, Debug, Serialize)]
pub struct Behind {
    pub running: String,
    pub commits: i64,
    pub repo: String,
    pub branch: String,
}

/// By app id.
pub type Versions = Arc<Mutex<HashMap<String, Behind>>>;

/// The commit that an app runs, if its image is tagged with one.
fn running(db: &Connection, app: &str) -> Result<Option<String>> {
    let mut stmt = db.prepare_cached("SELECT image FROM containers WHERE app = ? ORDER BY last_seen DESC, first_seen DESC LIMIT 20")?;
    let images = stmt.query_map([app], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
    Ok(images.iter().map(|i| tag(i)).find(|t| is_commit(t)).map(ToOwned::to_owned))
}

/// Asks GitHub every 15 minutes, and soon after a deploy.
pub async fn watch(cfg: Arc<Config>, reader: Reader, versions: Versions) {
    let http = crate::alerts::agent();
    let mut round = 0u32;
    loop {
        for app in cfg.file.apps.iter().filter(|a| a.repo.is_some()) {
            let (id, repo) = (app.id.clone(), app.repo.clone().unwrap_or_default());
            let branch = app.branch.clone().unwrap_or_else(|| "main".into());
            let Ok(Some(commit)) = reader.run(move |db| running(db, &id)).await else { continue };
            let known = versions.lock().unwrap().get(&app.id).is_some_and(|b| b.running == commit);
            if known && !round.is_multiple_of(15) {
                continue;
            }
            let (http, token) = (http.clone(), cfg.github_token.clone());
            let url = format!("https://api.github.com/repos/{repo}/compare/{commit}...{branch}?per_page=1");
            let answer = tokio::task::spawn_blocking(move || -> Result<Value> {
                let mut req = http.get(url).header("Accept", "application/vnd.github+json");
                if let Some(token) = token {
                    req = req.header("Authorization", format!("Bearer {token}"));
                }
                Ok(serde_json::from_str(&req.call()?.body_mut().read_to_string()?)?)
            })
            .await;
            let mut versions = versions.lock().unwrap();
            match answer {
                Ok(Ok(v)) => {
                    let commits = v["ahead_by"].as_i64().unwrap_or(0);
                    versions.insert(app.id.clone(), Behind { running: commit, commits, repo, branch });
                }
                // Better nothing than an old number.
                Ok(Err(e)) => {
                    if versions.remove(&app.id).is_some() || round == 0 {
                        eprintln!("warning: GitHub, {repo}: {e}");
                    }
                }
                Err(_) => {}
            }
        }
        round += 1;
        tokio::time::sleep(Duration::from_secs(60)).await;
    }
}
