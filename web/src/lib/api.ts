// Types mirror the Rust API (src/api.rs). Times are seconds since 1970, except for log
// entries: those are nanoseconds, as strings.

export type AppState = 'ok' | 'warning' | 'down' | 'unknown'

export interface Container {
  name: string
  service: string
  image: string
  running: boolean
  health: string
  cpu: number | null
  memory: number | null
  memory_limit: number | null
  uptime: number | null
  restarts: number
  last_seen: number
}

export interface Check {
  url: string
  up: boolean
  fresh: boolean
  since: number
  status: number | null
  error: string
  ms: number | null
  cert_days: number | null
}

export interface App {
  id: string
  name: string
  host: string | null
  configured: boolean
  state: AppState
  reasons: string[]
  containers: Container[]
  services: string[]
  checks: Check[]
  errors: number
}

export interface Host {
  cpu: number | null
  memory: number | null
  memory_total: number | null
  disk: number | null
  disk_free: number | null
  load: number | null
  cores: number | null
}

export interface Alert {
  id: number
  app: string
  severity: 'warning' | 'critical'
  title: string
  detail: string
  started: number
  resolved: number | null
}

export interface Overview {
  now: number
  last_report: number
  host: Host
  apps: App[]
  alerts: Alert[]
  deploys: Deploy[]
}

export interface Entry {
  ts: string
  id: number
  severity: number
  app: string
  service: string
  body: string
  attrs: Record<string, unknown>
  trace: string
  span: string
}

export interface Detail {
  app: App
  uptime: { day: number | null; month: number | null }
  problems: { count: number; last: Entry }[]
  /** Requests by name, last 24 hours; times in ms. */
  operations: { name: string; count: number; errors: number; p50: number; p95: number }[]
  /** Names of the metrics that the app has. */
  metrics: string[]
  alerts: Alert[]
  deploys: Deploy[]
  /** How far the running commit is behind its branch on GitHub. */
  behind: { running: string; commits: number; repo: string; branch: string } | null
}

export interface Deploy {
  app: string
  services: string[]
  from: string
  to: string
  time: number
}

export interface Traffic {
  traffic: {
    requests: number
    sites: { app: string; requests: number; refused: number; failed: number }[]
    clients: { address: string; private: boolean; requests: number; refused: number; last: number; agent: string; flags: string[] }[]
    failing: { app: string; path: string; status: number; count: number; probe: boolean }[]
  }
  /** null: the server's /proc is not there to read. */
  ports: { address: string; port: number; reach: 'all' | 'lan' | 'tailnet' | 'local' }[] | null
  expected_ports: number[]
}

/** Where a request entered a service. */
export interface Trace {
  trace: string
  span: string
  app: string
  service: string
  name: string
  start: number
  ms: number
  error: boolean
  status: number | null
  /** In the whole trace. */
  spans: number
  errors: number
}

export interface Span {
  id: string
  parent: string
  app: string
  service: string
  name: string
  kind: number
  /** Nanoseconds, as a string. */
  start: string
  ms: number
  error: boolean
  message: string
  attrs: Record<string, unknown>
  events: { ts: string; name: string; attrs: Record<string, unknown> }[]
  resource: Record<string, unknown>
}

export interface Metric {
  name: string
  kind: 'gauge' | 'counter' | 'histogram'
  unit: string
  apps: string[]
  labels: string[]
}

export interface Volume {
  from: number
  to: number
  step: number
  /** Time, then entries: debug, info, warn, error. */
  rows: [number, number, number, number, number][]
}

export interface Line {
  label: string
  points: [number, number][]
}

export interface Chart {
  from: number
  to: number
  step: number
  kind: 'gauge' | 'counter' | 'histogram' | ''
  unit: string
  agg: string
  lines: Line[]
  hidden: number
}

export type Params = Record<string, string | number | undefined>

async function get<T>(path: string, params: Params = {}, signal?: AbortSignal): Promise<T> {
  const q = new URLSearchParams()
  for (const [k, v] of Object.entries(params)) if (v !== undefined && v !== '') q.set(k, String(v))
  let res: Response
  try {
    res = await fetch(`/api/${path}${q.size ? `?${q}` : ''}`, { signal })
  } catch (e) {
    if (signal?.aborted) throw e
    throw new Error('The server cannot be reached. Is this device on the tailnet?')
  }
  if (!res.ok) {
    const body = await res.json().catch(() => null)
    throw new Error(body?.error ?? `The server answered ${res.status}.`)
  }
  return res.json()
}

export const api = {
  overview: () => get<Overview>('overview'),
  app: (id: string) => get<Detail>(`apps/${encodeURIComponent(id)}`),
  logs: (p: Params, signal?: AbortSignal) => get<{ entries: Entry[]; next: string | null; newest: number }>('logs', p, signal),
  volume: (p: Params, signal?: AbortSignal) => get<Volume>('logs/volume', p, signal),
  traces: (p: Params, signal?: AbortSignal) => get<{ traces: Trace[]; next: string | null }>('traces', p, signal),
  trace: (id: string) => get<{ trace: string; spans: Span[]; logs: Entry[] }>(`traces/${encodeURIComponent(id)}`),
  metrics: () => get<Metric[]>('metrics'),
  chart: (p: Params, signal?: AbortSignal) => get<Chart>('metrics/query', p, signal),
  traffic: (p: Params, signal?: AbortSignal) => get<Traffic>('traffic', p, signal),
  alerts: () => get<{ alerts: Alert[]; rules: { name: string; text: string }[]; notify: boolean }>('alerts'),
}
