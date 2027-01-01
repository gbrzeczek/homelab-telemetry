<script setup lang="ts">
// Lines over time, with a crosshair that reads every line at once (also with the arrow keys).
// Drag to zoom in.
import { useElementSize } from '@vueuse/core'
import { computed, ref, useTemplateRef } from 'vue'
import type { Line } from '@/lib/api'
import { clock, clockSeconds, date } from '@/lib/format'

const props = withDefaults(
  defineProps<{
    lines: Line[]
    from: number
    to: number
    step: number
    format: (n: number) => string
    /** Names the chart for screen readers, and a single line in the tooltip. */
    label: string
    /** Fixed top of the scale, such as 100 for percentages. */
    max?: number
    /** The scale counts in 1024s, so that its marks are round numbers of KB or MB. */
    bytes?: boolean
    height?: number
    /** Moments to point out, such as deploys. */
    marks?: { time: number; text: string }[]
  }>(),
  { height: 150, max: undefined, marks: () => [] },
)
const emit = defineEmits<{ zoom: [from: number, to: number] }>()

const box = useTemplateRef('box')
const { width } = useElementSize(box)
const pad = { top: 8, right: 6, bottom: 20, left: 50 }
const w = computed(() => Math.max(width.value, 120))
const innerW = computed(() => w.value - pad.left - pad.right)
const innerH = computed(() => props.height - pad.top - pad.bottom)
const color = (i: number) => `var(--chart-${(i % 8) + 1})`

const top = computed(() => {
  if (props.max) return props.max
  const m = Math.max(0, ...props.lines.flatMap((l) => l.points.map((p) => p[1])))
  if (!m) return 1
  const k = props.bytes ? 1024 ** Math.floor(Math.log2(m) / 10) : 1
  const unit = k * 10 ** Math.floor(Math.log10(m / k))
  return [1, 2, 4, 5, 10].map((n) => n * unit).find((n) => n >= m * 1.05) ?? 20 * unit
})
const x = (t: number) => pad.left + ((t - props.from) / (props.to - props.from)) * innerW.value
const y = (v: number) => pad.top + innerH.value * (1 - Math.min(v, top.value) / top.value)

/** Runs without a hole: missing data must not look like a straight line. */
function runs(points: Line['points']) {
  const out: Line['points'][] = []
  for (const p of points) {
    const last = out.at(-1)
    if (last && p[0] - last.at(-1)![0] <= props.step * 2.5) last.push(p)
    else out.push([p])
  }
  return out
}
const at = (p: [number, number]) => `${x(Math.max(p[0], props.from)).toFixed(1)},${y(p[1]).toFixed(1)}`
const path = (points: Line['points']) => runs(points).map((r) => `M${r.map(at).join('L')}${r.length === 1 ? 'h.01' : ''}`).join('')
const area = (points: Line['points']) =>
  runs(points).map((r) => `M${x(Math.max(r[0]![0], props.from)).toFixed(1)},${y(0)}L${r.map(at).join('L')}V${y(0)}Z`).join('')

const ticks = computed(() => {
  const n = w.value < 380 ? 2 : w.value < 700 ? 3 : 5
  const span = props.to - props.from
  return Array.from({ length: n + 1 }, (_, i) => {
    const t = props.from + (span * i) / n
    return { t, text: span > 3 * 86_400 || (span >= 86_400 && i === 0) ? date(t) : clock(t), anchor: i === 0 ? 'start' : i === n ? 'end' : 'middle' }
  })
})

const times = computed(() => [...new Set(props.lines.flatMap((l) => l.points.map((p) => p[0])))].sort((a, b) => a - b))
const hover = ref<number>()
const drag = ref<number>()
const timeAt = (e: PointerEvent) => {
  const px = e.clientX - (e.currentTarget as Element).getBoundingClientRect().left
  return props.from + Math.min(Math.max((px - pad.left) / innerW.value, 0), 1) * (props.to - props.from)
}
function onMove(e: PointerEvent) {
  const t = timeAt(e)
  hover.value = times.value.reduce<number | undefined>((best, v) => (best === undefined || Math.abs(v - t) < Math.abs(best - t) ? v : best), undefined)
}
function onUp(e: PointerEvent) {
  if (drag.value === undefined) return
  const [a, b] = [drag.value, timeAt(e)].sort((a, b) => a - b) as [number, number]
  drag.value = undefined
  if (x(b) - x(a) > 8) emit('zoom', a, Math.max(b, a + 120))
}
function onKey(e: KeyboardEvent) {
  const by = { ArrowLeft: -1, ArrowRight: 1 }[e.key]
  if (!by || !times.value.length) return
  e.preventDefault()
  const i = hover.value === undefined ? times.value.length : times.value.indexOf(hover.value)
  hover.value = times.value[Math.min(Math.max(i + by, 0), times.value.length - 1)]
}
const shownMarks = computed(() => props.marks.filter((m) => m.time > props.from && m.time < props.to))
const reading = computed(() => {
  const t = hover.value
  if (t === undefined) return
  const rows = props.lines.map((l, i) => ({ label: l.label || props.label, color: color(i), v: l.points.find((p) => p[0] === t)?.[1] }))
  const time = `${props.to - props.from > 86_400 ? `${date(t)}, ` : ''}${props.step < 60 ? clockSeconds(t) : clock(t)}`
  const mark = shownMarks.value.find((m) => Math.abs(x(m.time) - x(t)) < 6)?.text
  return { mark, x: x(Math.max(t, props.from)), time, rows: rows.filter((r) => r.v !== undefined) as { label: string; color: string; v: number }[] }
})
</script>

<template>
  <div>
    <div ref="box" class="relative" :style="{ height: `${height}px` }">
      <svg
        :width="w" :height="height" role="img" :aria-label="label" tabindex="0"
        class="focus-visible:ring-ring/60 absolute inset-0 touch-pan-y rounded-sm outline-none select-none focus-visible:ring-2"
        @pointermove="onMove" @pointerleave="((hover = undefined), (drag = undefined))" @pointerdown="$event.pointerType === 'mouse' && (drag = timeAt($event))" @pointerup="onUp"
        @keydown="onKey" @blur="hover = undefined"
      >
        <g v-for="f in [0, 0.5, 1]" :key="f">
          <line :x1="pad.left" :x2="w - pad.right" :y1="y(top * f)" :y2="y(top * f)" stroke="var(--chart-grid)" />
          <text :x="pad.left - 8" :y="y(top * f) + 3.5" text-anchor="end" class="fill-muted-foreground text-[10.5px] tabular-nums">{{ format(top * f) }}</text>
        </g>
        <text v-for="t in ticks" :key="t.t" :x="x(t.t)" :y="height - 4" :text-anchor="t.anchor" class="fill-muted-foreground text-[10.5px] tabular-nums">{{ t.text }}</text>
        <line v-for="m in shownMarks" :key="m.time" :x1="x(m.time)" :x2="x(m.time)" :y1="pad.top" :y2="pad.top + innerH" stroke="var(--muted-foreground)" stroke-dasharray="2 3"><title>{{ m.text }}</title></line>
        <path v-if="lines.length === 1" :d="area(lines[0]!.points)" :fill="color(0)" opacity="0.1" />
        <path v-for="(l, i) in lines" :key="l.label" :d="path(l.points)" fill="none" :stroke="color(i)" stroke-width="2" stroke-linejoin="round" stroke-linecap="round" />
        <rect v-if="drag !== undefined && hover" :x="Math.min(x(drag), x(hover))" :width="Math.abs(x(hover) - x(drag))" :y="pad.top" :height="innerH" fill="var(--ring)" opacity="0.15" />
        <g v-if="reading">
          <line :x1="reading.x" :x2="reading.x" :y1="pad.top" :y2="pad.top + innerH" stroke="var(--muted-foreground)" opacity="0.5" />
          <circle v-for="r in reading.rows" :key="r.label" :cx="reading.x" :cy="y(r.v)" r="4" :fill="r.color" stroke="var(--background)" stroke-width="2" />
        </g>
      </svg>
      <p v-if="!times.length" class="text-muted-foreground absolute inset-0 flex items-center justify-center">No data in this range</p>
      <div
        v-if="reading" aria-live="polite"
        class="bg-popover pointer-events-none absolute top-1 z-10 min-w-32 rounded-md border px-2.5 py-1.5 text-[12px] shadow-md"
        :style="reading.x > w / 2 ? { right: `${w - reading.x + 10}px` } : { left: `${reading.x + 10}px` }"
      >
        <p class="text-muted-foreground tabular-nums">{{ reading.time }}</p>
        <p v-if="reading.mark">{{ reading.mark }}</p>
        <p v-for="r in reading.rows" :key="r.label" class="flex items-center gap-2 whitespace-nowrap">
          <span class="h-0.5 w-2.5 rounded-full" :style="{ background: r.color }" />
          <span class="text-muted-foreground max-w-56 truncate">{{ r.label }}</span><span class="ml-auto pl-3 font-medium tabular-nums">{{ format(r.v) }}</span>
        </p>
      </div>
    </div>
    <ul v-if="lines.length > 1" class="mt-1 flex flex-wrap gap-x-4 gap-y-0.5 pl-[50px] text-[12px]">
      <li v-for="(l, i) in lines" :key="l.label" class="flex min-w-0 items-center gap-1.5">
        <span class="h-0.5 w-2.5 shrink-0 rounded-full" :style="{ background: color(i) }" />
        <span class="text-muted-foreground truncate">{{ l.label }}</span>
        <span v-if="l.points.length" class="tabular-nums">{{ format(l.points.at(-1)![1]) }}</span>
      </li>
    </ul>
  </div>
</template>
