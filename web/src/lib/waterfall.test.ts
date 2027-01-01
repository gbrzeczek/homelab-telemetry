import { expect, test } from 'vitest'
import type { Span } from './api'
import { waterfall } from './waterfall'

const span = (id: string, parent: string, start: number, ms: number) => ({ id, parent, start: String(1_798_764_240_000_000_000n + BigInt(start) * 1_000_000n), ms }) as Span

test('a tree in order, with lost parents at the top', () => {
  const { rows, total } = waterfall([span('a', 'browser', 0, 100), span('b', 'a', 10, 20), span('c', 'b', 15, 5), span('d', 'a', 40, 90), span('x', 'late', 50, 1)])
  expect(rows.map((r) => [r.span.id, r.depth, r.offset])).toEqual([['a', 0, 0], ['b', 1, 10], ['c', 2, 15], ['d', 1, 40], ['x', 0, 50]])
  expect(total).toBe(130)
  expect(waterfall([]).rows).toEqual([])
})
