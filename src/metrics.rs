//! Reading metrics: charts over any range, and the latest values for states and alerts.

use std::collections::{BTreeMap, HashMap};

use anyhow::{Result, bail};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    otlp::Attrs,
    store::{FINE_SECONDS, RAW_SECONDS},
};

/// At least `seconds`, rounded up to a step that people use.
pub fn nice_step(seconds: i64) -> i64 {
    const STEPS: [i64; 13] = [30, 60, 120, 300, 600, 900, 1800, 3600, 7200, 10_800, 21_600, 43_200, 86_400];
    STEPS.into_iter().find(|s| *s >= seconds).unwrap_or((seconds / 86_400 + 1) * 86_400)
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Query {
    pub name: String,
    pub app: Option<String>,
    pub service: Option<String>,
    /// JSON object of labels that must match.
    pub labels: Option<String>,
    /// One line per value of this: `app`, `service` or a label.
    pub by: Option<String>,
    /// Gauges: sum (of the series; default), avg, max. Counters: rate per second (default),
    /// total. Histograms: p50, p95 (default), p99, avg, rate, total.
    pub agg: Option<String>,
    pub from: Option<i64>,
    pub to: Option<i64>,
    /// Roughly how many points to return.
    pub points: Option<i64>,
}

/// Every metric, with the apps that send it and its labels.
pub fn catalog(db: &Connection) -> Result<Value> {
    let mut stmt = db.prepare(
        "SELECT name, kind, unit, json_group_array(DISTINCT app), (SELECT json_group_array(DISTINCT j.key) FROM series x, json_each(x.attrs) j WHERE x.name = s.name)
         FROM series s GROUP BY name, kind ORDER BY name",
    )?;
    let rows = stmt.query_map([], |r| {
        let list = |i| Ok::<_, rusqlite::Error>(serde_json::from_str::<Value>(&r.get::<_, String>(i)?).unwrap_or_default());
        Ok(json!({ "name": r.get::<_, String>(0)?, "kind": r.get::<_, String>(1)?, "unit": r.get::<_, String>(2)?, "apps": list(3)?, "labels": list(4)? }))
    })?;
    Ok(Value::Array(rows.collect::<Result<_, _>>()?))
}

/// The names of one app's metrics.
pub fn names(db: &Connection, app: &str) -> Result<Vec<String>> {
    Ok(db
        .prepare_cached("SELECT DISTINCT name FROM series WHERE app = ? ORDER BY name")?
        .query_map([app], |r| r.get(0))?
        .collect::<Result<_, _>>()?)
}

#[derive(Serialize)]
pub struct Line {
    pub label: String,
    pub points: Vec<(i64, f64)>,
}

#[derive(Default)]
struct Cell {
    /// Gauges: one average per series. Others: added up.
    sum: f64,
    count: f64,
    series: f64,
    max: f64,
    buckets: Vec<f64>,
}

/// The value below which the share `q` of a histogram's values lies.
pub fn percentile(bounds: &[f64], buckets: &[f64], max: Option<f64>, q: f64) -> Option<f64> {
    let total: f64 = buckets.iter().sum();
    if total <= 0.0 || buckets.len() != bounds.len() + 1 {
        return None;
    }
    let (mut before, want) = (0.0, q * total);
    for (i, n) in buckets.iter().enumerate() {
        if *n > 0.0 && before + n >= want {
            let low = if i == 0 { 0.0 } else { bounds[i - 1] };
            let high = bounds.get(i).copied().unwrap_or_else(|| max.unwrap_or(low).max(low));
            return Some(low + (high - low) * (want - before) / n);
        }
        before += n;
    }
    None
}

pub fn query(db: &Connection, q: &Query, now: i64) -> Result<Value> {
    let to = q.to.unwrap_or(now);
    let from = q.from.unwrap_or(to - 3600).min(to - 60);
    let mut step = nice_step((to - from) / q.points.unwrap_or(120).clamp(10, 500));
    // The finest level that still has the data, and the next finer one for the newest part,
    // which has not been summed up yet.
    let (table, finer, width) = if step >= 3600 || from < now - FINE_SECONDS {
        ("points_1h", "points_5m", 3600)
    } else if step >= 300 || from < now - RAW_SECONDS {
        ("points_5m", "points", 300)
    } else {
        ("points", "", 1)
    };
    step = step.max(width);

    let labels: Attrs = match q.labels.as_deref().filter(|l| !l.is_empty()) {
        Some(l) => serde_json::from_str(l)?,
        None => Attrs::new(),
    };
    let mut stmt = db.prepare_cached(
        "SELECT id, app, service, attrs, kind, unit, bounds FROM series
         WHERE name = ?1 AND (?2 IS NULL OR app = ?2) AND (?3 IS NULL OR service = ?3)",
    )?;
    let (mut kind, mut unit, mut bounds) = (String::new(), String::new(), Vec::<f64>::new());
    let mut found = Vec::new();
    let mut rows =
        stmt.query(params![q.name, q.app.as_deref().filter(|a| !a.is_empty()), q.service.as_deref().filter(|s| !s.is_empty())])?;
    while let Some(r) = rows.next()? {
        let attrs: Attrs = serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or_default();
        if labels.iter().any(|(k, v)| attrs.get(k) != Some(v)) {
            continue;
        }
        if kind.is_empty() {
            (kind, unit) = (r.get(4)?, r.get(5)?);
            bounds = serde_json::from_str(&r.get::<_, String>(6)?).unwrap_or_default();
        } else if kind != r.get::<_, String>(4)? {
            continue;
        }
        let label = match q.by.as_deref().unwrap_or("") {
            "" => String::new(),
            "app" => r.get(1)?,
            "service" => r.get(2)?,
            key => match attrs.get(key) {
                Some(Value::String(s)) => s.clone(),
                Some(v) => v.to_string(),
                None => "–".into(),
            },
        };
        found.push((r.get::<_, i64>(0)?, label));
    }

    let agg = q.agg.as_deref().filter(|a| !a.is_empty()).unwrap_or(match kind.as_str() {
        "counter" => "rate",
        "histogram" => "p95",
        _ => "sum",
    });
    let known: &[&str] = match kind.as_str() {
        "counter" => &["rate", "total"],
        "histogram" => &["p50", "p95", "p99", "avg", "rate", "total"],
        _ => &["sum", "avg", "max"],
    };
    if !kind.is_empty() && !known.contains(&agg) {
        bail!("{} is a {kind}: use {}", q.name, known.join(", "));
    }

    let part = |table: &str, extra: &str| {
        format!("SELECT ts / ?4 * ?4 AS t, count, sum, min, max, buckets FROM {table} WHERE series = ?1 AND ts >= ?2 AND ts < ?3{extra}")
    };
    let mut source = part(table, "");
    if !finer.is_empty() {
        source += " UNION ALL ";
        source += &part(finer, &format!(" AND ts >= (SELECT coalesce(max(ts), 0) + {width} FROM {table} WHERE series = ?1)"));
    }
    let mut stmt = db.prepare(&format!(
        "SELECT t, sum(count), sum(sum), max(coalesce(max, sum / count)), add_buckets(buckets) FROM ({source}) GROUP BY t"
    ))?;
    let mut cells: HashMap<String, BTreeMap<i64, Cell>> = HashMap::new();
    for (id, label) in found {
        let line = cells.entry(label).or_default();
        let mut rows = stmt.query(params![id, from, to, step])?;
        while let Some(r) = rows.next()? {
            let c = line.entry(r.get(0)?).or_default();
            let (count, sum): (f64, f64) = (r.get(1)?, r.get(2)?);
            c.series += 1.0;
            c.sum += if kind == "gauge" { sum / count } else { sum };
            c.count += count;
            c.max = c.max.max(r.get::<_, Option<f64>>(3)?.unwrap_or(f64::MIN));
            if let Some(b) = r.get::<_, Option<String>>(4)? {
                let b: Vec<f64> = serde_json::from_str(&b).unwrap_or_default();
                c.buckets.resize(b.len(), 0.0);
                c.buckets.iter_mut().zip(b).for_each(|(a, b)| *a += b);
            }
        }
    }

    let first = cells.values().filter_map(|l| l.keys().next()).min().copied();
    let mut lines: Vec<Line> = cells
        .into_iter()
        .filter(|(_, cells)| !cells.is_empty())
        .map(|(label, mut cells)| {
            // Nothing happened is a 0 for counts; for a gauge it is missing data.
            if matches!(agg, "rate" | "total") {
                let mut t = first.unwrap_or(to);
                while t < to {
                    cells.entry(t).or_default();
                    t += step;
                }
            }
            let points = cells.into_iter().filter_map(|(t, c)| {
                let seconds = step.min(to - t).max(1) as f64;
                let v = match (agg, kind.as_str()) {
                    ("rate", "histogram") => c.count / seconds,
                    ("total", "histogram") => c.count,
                    ("rate", _) => c.sum / seconds,
                    ("avg", "histogram") => c.sum / c.count,
                    ("avg", _) => c.sum / c.series,
                    ("max", _) => c.max,
                    ("p50" | "p95" | "p99", _) => percentile(&bounds, &c.buckets, None, agg[1..].parse::<f64>().unwrap_or(50.0) / 100.0)?,
                    _ => c.sum,
                };
                v.is_finite().then_some((t, v))
            });
            Line { label, points: points.collect() }
        })
        .collect();
    // The largest first; the chart shows as many as it has colours for.
    let weight = |l: &Line| l.points.iter().map(|p| p.1).sum::<f64>() / l.points.len().max(1) as f64;
    lines.sort_by(|a, b| weight(b).total_cmp(&weight(a)).then_with(|| a.label.cmp(&b.label)));
    let hidden = lines.len().saturating_sub(8);
    lines.truncate(8);
    Ok(json!({ "from": from, "to": to, "step": step, "kind": kind, "unit": unit, "agg": agg, "lines": lines, "hidden": hidden }))
}

pub struct Latest {
    pub app: String,
    pub service: String,
    pub attrs: Attrs,
    pub value: f64,
}

/// The newest value of every series of a metric that had one since `since`.
pub fn latest(db: &Connection, name: &str, since: i64) -> Result<Vec<Latest>> {
    let mut stmt = db.prepare_cached(
        "SELECT app, service, attrs, (SELECT sum FROM points WHERE series = s.id AND ts >= ?2 ORDER BY ts DESC LIMIT 1) AS v
         FROM series s WHERE name = ?1 AND v IS NOT NULL",
    )?;
    let rows = stmt.query_map(params![name, since], |r| {
        let attrs: String = r.get(2)?;
        Ok(Latest { app: r.get(0)?, service: r.get(1)?, attrs: serde_json::from_str(&attrs).unwrap_or_default(), value: r.get(3)? })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Lowest value and number of points per series since `since`: "above the limit all that time".
pub fn lowest(db: &Connection, name: &str, since: i64) -> Result<Vec<(Latest, i64)>> {
    let mut stmt = db.prepare_cached(
        "SELECT s.app, s.service, s.attrs, min(p.sum), count(*) FROM series s CROSS JOIN points p ON p.series = s.id AND p.ts >= ?2
         WHERE s.name = ?1 GROUP BY s.id",
    )?;
    let rows = stmt.query_map(params![name, since], |r| {
        let attrs: String = r.get(2)?;
        let l = Latest { app: r.get(0)?, service: r.get(1)?, attrs: serde_json::from_str(&attrs).unwrap_or_default(), value: r.get(3)? };
        Ok((l, r.get(4)?))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// How much counters grew since `since`, by app and service.
pub fn growth(db: &Connection, name: &str, since: i64) -> Result<HashMap<(String, String), f64>> {
    let mut stmt = db.prepare_cached(
        "SELECT s.app, s.service, sum(p.sum) FROM series s CROSS JOIN points p ON p.series = s.id AND p.ts >= ?2 WHERE s.name = ?1 GROUP BY 1, 2",
    )?;
    let rows = stmt.query_map(params![name, since], |r| Ok(((r.get(0)?, r.get(1)?), r.get(2)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles() {
        let bounds = [10.0, 100.0, 1000.0];
        assert_eq!(percentile(&bounds, &[0.0, 10.0, 0.0, 0.0], None, 0.5), Some(55.0));
        assert_eq!(percentile(&bounds, &[5.0, 5.0, 0.0, 0.0], None, 0.5), Some(10.0));
        // Beyond the last bound there is no upper limit to go by.
        assert_eq!(percentile(&bounds, &[0.0, 0.0, 0.0, 4.0], None, 0.99), Some(1000.0));
        assert_eq!(percentile(&bounds, &[0.0; 4], None, 0.5), None);
    }

    #[test]
    fn steps() {
        assert_eq!((nice_step(1), nice_step(61), nice_step(90_000)), (30, 120, 172_800));
    }
}
