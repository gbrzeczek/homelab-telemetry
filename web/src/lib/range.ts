import { computed } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { now } from './store'

export const ranges = { '1h': 3600, '6h': 21_600, '24h': 86_400, '7d': 604_800, '30d': 2_592_000, '1y': 31_536_000 } as const
export type Range = keyof typeof ranges

/** The time range in the address: `range=6h`, or `from` and `to` after zooming in. */
export function useRange(fallback: Range = '24h') {
  const route = useRoute()
  const router = useRouter()
  const name = computed<Range | 'custom'>(() => {
    const { range, from, to } = route.query
    if (from && to) return 'custom'
    return typeof range === 'string' && range in ranges ? (range as Range) : fallback
  })
  const bounds = computed(() => {
    if (name.value === 'custom') return { from: Number(route.query.from), to: Number(route.query.to) }
    const to = Math.ceil(now.value)
    return { from: to - ranges[name.value], to }
  })
  const pick = (r: Range) => router.replace({ query: { ...route.query, range: r === fallback ? undefined : r, from: undefined, to: undefined } })
  const zoom = (from: number, to: number) => router.push({ query: { ...route.query, range: undefined, from: Math.floor(from), to: Math.ceil(to) } })
  return { name, bounds, pick, zoom }
}
