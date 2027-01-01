//! OTLP messages to plain rows. Nothing here knows about storage or the apps.

use opentelemetry_proto::tonic::{
    collector::{logs::v1::ExportLogsServiceRequest, metrics::v1::ExportMetricsServiceRequest, trace::v1::ExportTraceServiceRequest},
    common::v1::{AnyValue, KeyValue, any_value},
    metrics::v1::{AggregationTemporality, metric, number_data_point},
    resource::v1::Resource,
    trace::v1::status::StatusCode,
};
use serde_json::{Map, Value, json};

/// Attributes with sorted keys, so that equal sets have equal JSON.
pub type Attrs = Map<String, Value>;

#[derive(Debug)]
pub struct Log {
    /// Nanoseconds since 1970, like everywhere in OTLP.
    pub ts: i64,
    /// OpenTelemetry severity number: 1-4 trace, 5 debug, 9 info, 13 warn, 17 error, 21 fatal.
    pub severity: i32,
    pub body: String,
    pub attrs: Attrs,
    pub trace_id: String,
    pub span_id: String,
}

#[derive(Debug, Default)]
pub struct Span {
    pub trace_id: String,
    pub span_id: String,
    pub parent_id: String,
    pub name: String,
    pub kind: i32,
    pub start: i64,
    pub duration: i64,
    pub error: bool,
    pub message: String,
    pub attrs: Attrs,
    pub events: Vec<Value>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// A level: memory in use.
    Gauge,
    /// A count that only grows. Stored as the increase per point.
    Counter,
    Histogram,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Point {
    pub start: i64,
    pub ts: i64,
    /// Values in this point; 1 for gauges and counters.
    pub count: f64,
    pub sum: f64,
    pub min: Option<f64>,
    pub max: Option<f64>,
    /// Count per histogram bucket; empty without buckets.
    pub buckets: Vec<f64>,
}

#[derive(Debug)]
pub struct Metric {
    pub name: String,
    pub unit: String,
    pub kind: Kind,
    /// The values are totals since `start`, not since the previous point.
    pub cumulative: bool,
    pub attrs: Attrs,
    pub bounds: Vec<f64>,
    pub point: Point,
}

fn value(v: Option<AnyValue>) -> Value {
    match v.and_then(|v| v.value) {
        Some(any_value::Value::StringValue(s)) => Value::String(s),
        Some(any_value::Value::BoolValue(b)) => b.into(),
        Some(any_value::Value::IntValue(i)) => i.into(),
        Some(any_value::Value::DoubleValue(d)) => d.into(),
        Some(any_value::Value::ArrayValue(a)) => a.values.into_iter().map(|v| value(Some(v))).collect(),
        Some(any_value::Value::KvlistValue(l)) => Value::Object(attrs(l.values)),
        Some(any_value::Value::BytesValue(b)) => Value::String(hex(&b)),
        _ => Value::Null,
    }
}

pub fn attrs(list: Vec<KeyValue>) -> Attrs {
    list.into_iter().map(|kv| (kv.key, value(kv.value))).collect()
}

pub fn hex(bytes: &[u8]) -> String {
    // OTLP's "not set" is either no bytes or only zeros.
    if bytes.iter().all(|b| *b == 0) {
        return String::new();
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn resource(r: Option<Resource>) -> Attrs {
    attrs(r.map(|r| r.attributes).unwrap_or_default())
}

/// A string attribute, or "".
pub fn text<'a>(attrs: &'a Attrs, key: &str) -> &'a str {
    attrs.get(key).and_then(Value::as_str).unwrap_or("")
}

/// The number for a level's name, for senders that set only that. Unknown counts as info.
fn severity(name: &str) -> i32 {
    match name.to_ascii_lowercase().as_str() {
        "trace" => 1,
        "debug" => 5,
        "warn" | "warning" => 13,
        "error" => 17,
        "fatal" | "critical" | "panic" => 21,
        _ => 9,
    }
}

pub fn logs(req: ExportLogsServiceRequest, now: i64) -> Vec<(Attrs, Vec<Log>)> {
    let mut out = Vec::new();
    for rl in req.resource_logs {
        let mut rows = Vec::new();
        for r in rl.scope_logs.into_iter().flat_map(|s| s.log_records) {
            let time = [r.time_unix_nano, r.observed_time_unix_nano].into_iter().find(|t| *t > 0);
            rows.push(Log {
                ts: time.map_or(now, |t| t as i64),
                severity: if r.severity_number > 0 { r.severity_number } else { severity(&r.severity_text) },
                body: match value(r.body) {
                    Value::String(s) => s,
                    Value::Null => String::new(),
                    other => other.to_string(),
                },
                attrs: attrs(r.attributes),
                trace_id: hex(&r.trace_id),
                span_id: hex(&r.span_id),
            });
        }
        out.push((resource(rl.resource), rows));
    }
    out
}

pub fn spans(req: ExportTraceServiceRequest) -> Vec<(Attrs, Vec<Span>)> {
    let mut out = Vec::new();
    for rs in req.resource_spans {
        let mut rows = Vec::new();
        for s in rs.scope_spans.into_iter().flat_map(|s| s.spans) {
            let status = s.status.unwrap_or_default();
            let start = s.start_time_unix_nano as i64;
            rows.push(Span {
                trace_id: hex(&s.trace_id),
                span_id: hex(&s.span_id),
                parent_id: hex(&s.parent_span_id),
                name: s.name,
                kind: s.kind,
                start,
                duration: (s.end_time_unix_nano as i64 - start).max(0),
                error: status.code == StatusCode::Error as i32,
                message: status.message,
                attrs: attrs(s.attributes),
                events: s
                    .events
                    .into_iter()
                    .map(|e| json!({ "ts": e.time_unix_nano.to_string(), "name": e.name, "attrs": attrs(e.attributes) }))
                    .collect(),
            });
        }
        out.push((resource(rs.resource), rows));
    }
    out
}

pub fn metrics(req: ExportMetricsServiceRequest) -> Vec<(Attrs, Vec<Metric>)> {
    let mut out = Vec::new();
    for rm in req.resource_metrics {
        let mut rows = Vec::new();
        for m in rm.scope_metrics.into_iter().flat_map(|s| s.metrics) {
            let (name, unit) = (m.name, m.unit);
            let mut add = |kind: Kind, cumulative, attributes, bounds, point| {
                let (name, unit) = (name.clone(), unit.clone());
                rows.push(Metric { name, unit, kind, cumulative, attrs: attrs(attributes), bounds, point });
            };
            let mut numbers = |points: Vec<opentelemetry_proto::tonic::metrics::v1::NumberDataPoint>, kind: Kind, cumulative| {
                for p in points {
                    let v = match p.value {
                        Some(number_data_point::Value::AsDouble(d)) if d.is_finite() => d,
                        Some(number_data_point::Value::AsInt(i)) => i as f64,
                        _ => continue,
                    };
                    let point =
                        Point { start: p.start_time_unix_nano as i64, ts: p.time_unix_nano as i64, count: 1.0, sum: v, ..Point::default() };
                    add(kind.clone(), cumulative, p.attributes, Vec::new(), point);
                }
            };
            match m.data {
                Some(metric::Data::Gauge(g)) => numbers(g.data_points, Kind::Gauge, false),
                Some(metric::Data::Sum(s)) => {
                    let cumulative = s.aggregation_temporality == AggregationTemporality::Cumulative as i32;
                    match (s.is_monotonic, cumulative) {
                        (true, c) => numbers(s.data_points, Kind::Counter, c),
                        // A count that can go down (open connections) reads like a gauge.
                        (false, true) => numbers(s.data_points, Kind::Gauge, false),
                        // Its level is unknown: only changes are sent. Rare; not supported.
                        (false, false) => {}
                    }
                }
                Some(metric::Data::Histogram(h)) => {
                    let cumulative = h.aggregation_temporality == AggregationTemporality::Cumulative as i32;
                    for p in h.data_points {
                        let complete = p.bucket_counts.len() == p.explicit_bounds.len() + 1;
                        let point = Point {
                            start: p.start_time_unix_nano as i64,
                            ts: p.time_unix_nano as i64,
                            count: p.count as f64,
                            sum: p.sum.unwrap_or(0.0),
                            // A total's extremes say nothing about one interval.
                            min: p.min.filter(|_| !cumulative),
                            max: p.max.filter(|_| !cumulative),
                            buckets: if complete { p.bucket_counts.iter().map(|c| *c as f64).collect() } else { Vec::new() },
                        };
                        let bounds = if complete { p.explicit_bounds } else { Vec::new() };
                        add(Kind::Histogram, cumulative, p.attributes, bounds, point);
                    }
                }
                // Exponential histograms and summaries: no SDK sends them by default.
                _ => {}
            }
        }
        out.push((resource(rm.resource), rows));
    }
    out
}
