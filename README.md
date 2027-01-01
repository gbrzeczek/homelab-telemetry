# homelab-telemetry

Logs, traces, metrics, health checks and alerts for the apps on one server, in one small program. Apps
send standard [OpenTelemetry](https://opentelemetry.io/); everything is stored in SQLite and shown
in a web UI.

It is made for a home server with about ten apps and one owner. It has no accounts, no query
language and no clustering. AI agents can read everything through MCP. Because only OTLP goes in, any other OpenTelemetry backend can take its
place without a change to the apps.

```text
apps ── logs, traces, metrics ─┐
container and server metrics ──┼─▶ OpenTelemetry Collector ─▶ homelab-telemetry ─▶ UI, ntfy, MCP
HTTP health checks ────────────┘        (collector/)           (SQLite)
```

- **[`collector/`](collector/config.yaml)** is the official Collector with our configuration. It
  receives OTLP from the apps, reads container and host metrics, and runs the health checks. If the
  backend is down, it keeps the data on disk and delivers it later.
- **The backend** (`src/`) stores, searches, charts and raises alerts. It has no access to Docker.
- **The UI** (`web/`) is embedded in the backend.

Container output is not collected. A log entry is here only if an app sent it as one, so
`docker logs` is still the place for a crash at startup, and for software that can't send OTLP.

## Try it

```bash
docker compose -f example/compose.yml up --build    # http://localhost:8080, watching itself
```

Or with made-up data, without Docker:

```bash
(cd web && npm ci && npm run build)
cargo run --release -- demo                          # http://localhost:8080
```

## Sending data from an app

Put the app on a Docker network with the Collector and set the standard variables. Every
OpenTelemetry SDK reads them:

```yaml
environment:
  OTEL_SERVICE_NAME: shop-api
  OTEL_EXPORTER_OTLP_ENDPOINT: http://collector:4318
  OTEL_EXPORTER_OTLP_PROTOCOL: http/protobuf
```

`service.name` decides which app the data belongs to: the app with that `id`, or that lists it in
`services`.

Use the SDK's logging bridge too (for example `otelslog` in Go): entries then carry their trace, and
the UI shows them together. With a server span per request, the app's page lists its operations
with their failures and response times, and `http.server.request.duration` fills its charts.

## Configuration

`TELEMETRY_CONFIG` names a JSON file with the apps (see [`example/apps.json`](example/apps.json)):

| Field | Meaning |
|---|---|
| `id` | Key of all stored data, and the address of the app's page. A new id starts a new history |
| `name` | Shown in the UI; the id by default |
| `projects` | Compose projects, if not the same as the id |
| `services` | `service.name`s, if not the same as the id |
| `host` | Public hostname: for a link, and to tell apart the apps behind one proxy |
| `repo`, `branch` | GitHub repository, to show how many commits of `main` are not deployed yet. Needs images tagged with the commit |
| `checks` | The URLs in the Collector's `checks.yaml` that belong to this app. The app is up while they answer with 2xx |

`ignore_containers` lists containers to leave out, such as `sandbox_*`. `expected_ports` lists ports
that may be open to the local network; any other one raises an alert.

| Variable | Default | Meaning |
|---|---|---|
| `TELEMETRY_DB` | `/data/telemetry.db` in the image | The database |
| `INGEST_ADDR` | `0.0.0.0:4318` | Where the Collector delivers |
| `UI_ADDR` | `0.0.0.0:8080` | UI and API |
| `PUBLIC_URL` | – | Address of the UI, for links in notifications |
| `NTFY_URL`, `NTFY_TOKEN` | – | [ntfy](https://ntfy.sh) topic for alerts; off when empty |
| `HEARTBEAT_URL` | – | Called every minute while telemetry arrives, for example a healthchecks.io check. It is the only way to hear about a server that is off |
| `GITHUB_TOKEN` | – | For `repo`, if it is private (read-only *Contents*) |
| `HOST_PROC` | – | Where the host's `/proc` is mounted, for the list of open ports |
| `RETENTION_LOGS_DAYS` | `30` | |
| `RETENTION_TRACES_DAYS` | `7` | |
| `RETENTION_METRICS_DAYS` | `365` | As 5-minute values after 3 days, hourly after 30 |
| `MAX_DB_GB` | `10` | Above this, the oldest logs and traces go first |
| `ALERT_DISK_PERCENT`, `ALERT_MEMORY_PERCENT`, `ALERT_CPU_PERCENT` | `85`, `90`, `90` | The server |
| `ALERT_CONTAINER_MEMORY_PERCENT` | `90` | Of the container's limit |
| `ALERT_CERT_DAYS` | `14` | |
| `ALERT_ERROR_LOGS_5M` | `20` | Error entries from one app in 5 minutes |

### Traffic

The Traffic page counts server spans where a request first arrives: at a proxy that sends traces
(Caddy's `tracing` directive), or at the app. It uses `client.address`, `url.path`,
`http.response.status_code`, `user_agent.original` and `server.address`.

### AI agents

```bash
claude mcp add --transport http homelab https://monitor.example.com/mcp \
  --header "Authorization: Basic $(printf 'user:password' | base64)"
```

An agent can then search logs and traces, follow one request, and query metrics. It can't change
anything.

## Security

- The backend has **no login**. Put the UI behind a proxy that has one, on a network that no other
  container shares. `INGEST_ADDR` belongs on a network with only the Collector.
- Any app that reaches the Collector can send data under any name. It can't read any.
- Query strings are removed from traces before they are stored. Everything else that an app puts
  into its logs and traces is kept, visitors' IP addresses included, for the times above.
- The Collector sees Docker through a proxy that allows only reading the container list and stats.

## Development

```bash
cargo run -- demo                 # API on :8080
cd web && npm run dev             # UI with live reload on :5173
cargo fmt && cargo clippy --all-targets && cargo test
```

| File | Does |
|---|---|
| `src/otlp.rs` | OTLP messages to rows |
| `src/store.rs` | Writing: who sent it, counters to increases, summaries, clean-up |
| `src/schema.rs` | The tables. Changes are new entries in `MIGRATIONS` |
| `src/logs.rs`, `src/traces.rs`, `src/metrics.rs` | Queries |
| `src/status.rs`, `src/alerts.rs` | The state of every app, and the alert rules |
| `src/traffic.rs`, `src/deploys.rs`, `src/ports.rs` | What those pages show |
| `src/api.rs`, `src/mcp.rs` | HTTP, and the tools for agents |
