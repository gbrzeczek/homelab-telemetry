import type { Span } from './api'

export interface Row {
  span: Span
  depth: number
  /** Milliseconds after the trace began. */
  offset: number
  children: number
}

/** Spans as a tree, children below their parent in order of time. */
export function waterfall(spans: Span[]): { rows: Row[]; total: number; start: bigint } {
  if (!spans.length) return { rows: [], total: 0, start: 0n }
  const ids = new Set(spans.map((s) => s.id))
  const children = new Map<string, Span[]>()
  for (const s of spans) {
    // A parent that is not stored (it was in the caller's browser, or is late) makes a root.
    const parent = ids.has(s.parent) && s.parent !== s.id ? s.parent : ''
    children.set(parent, [...(children.get(parent) ?? []), s])
  }
  const start = spans.reduce((a, s) => (BigInt(s.start) < a ? BigInt(s.start) : a), BigInt(spans[0]!.start))
  const offset = (s: Span) => Number(BigInt(s.start) - start) / 1e6
  const rows: Row[] = []
  const add = (s: Span, depth: number) => {
    const below = children.get(s.id) ?? []
    rows.push({ span: s, depth, offset: offset(s), children: below.length })
    // Deleted first, so that a loop in the data ends.
    children.delete(s.id)
    for (const c of below) add(c, depth + 1)
  }
  for (const s of children.get('') ?? []) add(s, 0)
  return { rows, total: Math.max(0.001, ...spans.map((s) => offset(s) + s.ms)), start }
}
