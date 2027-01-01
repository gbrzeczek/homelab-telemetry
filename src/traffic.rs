//! Who sends requests, from the traces: every HTTP request where it first reaches the server,
//! at the reverse proxy or at an app that has none in front.

use std::{collections::HashMap, net::IpAddr, sync::LazyLock};

use anyhow::Result;
use regex_lite::Regex;
use rusqlite::Connection;
use serde::Serialize;

use crate::config::Config;

const NS: i64 = 1_000_000_000;
/// From one client: requests in a minute, and refused requests (4xx) in five.
const BURST: usize = 600;
const REFUSED: usize = 50;

/// Paths that only vulnerability scanners ask for on these apps.
static SCANNER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)(/\.env|/\.git|/\.aws|/\.ssh|/\.ds_store|/\.htaccess|/\.svn|/wp-|/wordpress|\.php\d?$|/phpmyadmin|/pma/|/adminer|",
        r"/cgi-bin|/boaform|/hnap1|/actuator|/server-status|/console/|/manager/html|/vendor/phpunit|/solr/|/owa/|/autodiscover|",
        r"/etc/passwd|\.\./|/config\.json$|/backup\.(zip|tar|sql)|\.sql$|/eval-stdin)"
    ))
    .unwrap()
});

pub fn is_probe(path: &str) -> bool {
    SCANNER.is_match(path)
}

#[derive(Debug, Default, Serialize)]
pub struct Site {
    pub app: String,
    pub requests: usize,
    pub refused: usize,
    pub failed: usize,
}

#[derive(Debug, Default, Serialize)]
pub struct Client {
    pub address: String,
    /// On the tailnet or the local network, not from the internet.
    pub private: bool,
    pub requests: usize,
    pub refused: usize,
    pub last: i64,
    pub agent: String,
    /// What is suspicious about it, in words.
    pub flags: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct Failing {
    pub app: String,
    pub path: String,
    pub status: i64,
    pub count: usize,
    pub probe: bool,
}

#[derive(Debug, Serialize)]
pub struct Traffic {
    pub requests: usize,
    pub sites: Vec<Site>,
    pub clients: Vec<Client>,
    pub failing: Vec<Failing>,
}

pub fn is_private(address: &str) -> bool {
    match address.parse::<IpAddr>().map(|a| a.to_canonical()) {
        // 100.64.0.0/10 is Tailscale's.
        Ok(IpAddr::V4(a)) => a.is_private() || a.is_loopback() || a.octets()[0] == 100 && a.octets()[1] & 0xc0 == 64,
        Ok(IpAddr::V6(a)) => a.is_loopback() || a.segments()[0] & 0xfe00 == 0xfc00,
        Err(_) => false,
    }
}

/// The most in any `width` minutes in a row.
fn peak(minutes: &HashMap<i64, usize>, width: i64) -> usize {
    minutes.keys().map(|m| (m - width + 1..=*m).filter_map(|m| minutes.get(&m)).sum()).max().unwrap_or(0)
}

pub fn summary(db: &Connection, cfg: &Config, from: i64, to: i64) -> Result<Traffic> {
    #[derive(Default)]
    struct Seen {
        client: Client,
        probes: usize,
        probe: String,
        minutes: HashMap<i64, usize>,
        refused_minutes: HashMap<i64, usize>,
    }
    let (mut total, mut sites, mut clients, mut failing) =
        (0, HashMap::<String, Site>::new(), HashMap::<String, Seen>::new(), HashMap::<(String, String, i64), usize>::new());
    // Kind 2 is a server. Behind a proxy that is stored too, a request was counted already.
    let mut stmt = db.prepare_cached(
        "SELECT start, app, attrs ->> '$.\"server.address\"', coalesce(attrs ->> '$.\"client.address\"', ''), coalesce(attrs ->> '$.\"url.path\"', attrs ->> '$.\"http.route\"', name),
           CAST(coalesce(attrs ->> '$.\"http.response.status_code\"', 0) AS INTEGER), coalesce(attrs ->> '$.\"user_agent.original\"', '')
         FROM spans s WHERE entry AND kind = 2 AND start >= ? AND start < ?
           AND (parent_id = '' OR NOT EXISTS (SELECT 1 FROM spans p WHERE p.trace_id = s.trace_id AND p.span_id = s.parent_id))
         ORDER BY start DESC LIMIT 300000",
    )?;
    let mut rows = stmt.query([from * NS, to * NS])?;
    while let Some(r) = rows.next()? {
        let (start, sender): (i64, String) = (r.get(0)?, r.get(1)?);
        let host: Option<String> = r.get(2)?;
        let (address, path, agent): (String, String, String) = (r.get(3)?, r.get(4)?, r.get(6)?);
        let status: i64 = r.get(5)?;
        // The proxy answers for many apps: the hostname tells which.
        let app = host.and_then(|h| cfg.file.apps.iter().find(|a| a.host.as_deref() == Some(h.as_str()))).map_or(sender, |a| a.id.clone());
        let (refused, failed) = ((400..500).contains(&status), status >= 500);
        total += 1;
        let site = sites.entry(app.clone()).or_default();
        site.requests += 1;
        site.refused += usize::from(refused);
        site.failed += usize::from(failed);
        if refused || failed {
            *failing.entry((app, path.clone(), status)).or_default() += 1;
        }
        if address.is_empty() {
            continue;
        }
        let c = clients.entry(address).or_default();
        c.client.requests += 1;
        c.client.refused += usize::from(refused);
        if c.client.last == 0 {
            (c.client.last, c.client.agent) = (start / NS, agent.chars().take(160).collect());
        }
        let minute = start / NS / 60;
        *c.minutes.entry(minute).or_default() += 1;
        if refused {
            *c.refused_minutes.entry(minute).or_default() += 1;
        }
        if is_probe(&path) {
            c.probes += 1;
            c.probe = path;
        }
    }

    let mut clients: Vec<Client> = clients
        .into_iter()
        .map(|(address, mut s)| {
            if s.probes > 0 {
                s.client.flags.push(format!("looked for weak spots, such as {}", s.probe));
            }
            if peak(&s.minutes, 1) >= BURST {
                s.client.flags.push(format!("{} requests in one minute", peak(&s.minutes, 1)));
            }
            if peak(&s.refused_minutes, 5) >= REFUSED {
                s.client.flags.push(format!("{} refused requests in 5 minutes", peak(&s.refused_minutes, 5)));
            }
            Client { private: is_private(&address), address, ..s.client }
        })
        .collect();
    clients.sort_by(|a, b| b.flags.len().cmp(&a.flags.len()).then(b.requests.cmp(&a.requests)).then_with(|| a.address.cmp(&b.address)));
    clients.truncate(50);
    let mut sites: Vec<Site> = sites.into_iter().map(|(app, s)| Site { app, ..s }).collect();
    sites.sort_by(|a, b| b.requests.cmp(&a.requests).then_with(|| a.app.cmp(&b.app)));
    let mut failing: Vec<Failing> =
        failing.into_iter().map(|((app, path, status), count)| Failing { probe: is_probe(&path), app, path, status, count }).collect();
    // What real visitors run into matters more than what scanners guess.
    failing.sort_by(|a, b| a.probe.cmp(&b.probe).then(b.count.cmp(&a.count)).then_with(|| a.path.cmp(&b.path)));
    failing.truncate(50);
    Ok(Traffic { requests: total, sites, clients, failing })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probes() {
        for path in ["/.env", "/wp-login.php", "/a/../../etc/passwd", "/.GIT/config"] {
            assert!(is_probe(path), "{path}");
        }
        for path in ["/", "/api/groups/4", "/environment", "/static/config.js", "/phprases"] {
            assert!(!is_probe(path), "{path}");
        }
    }

    #[test]
    fn private_addresses() {
        for a in ["100.101.102.103", "192.168.1.4", "fd7a:115c:a1e0::1", "::ffff:10.0.0.1"] {
            assert!(is_private(a), "{a}");
        }
        for a in ["100.128.0.1", "8.8.8.8", "2606:4700::1", "", "x"] {
            assert!(!is_private(a), "{a}");
        }
    }
}
