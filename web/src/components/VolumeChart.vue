<script setup lang="ts">
// Log entries over time, by level. Click a bar, or drag, to look at that time only.
import { useElementSize } from '@vueuse/core'
import { computed, ref, useTemplateRef } from 'vue'
import type { Volume } from '@/lib/api'
import { clock, count, date } from '@/lib/format'

const props = defineProps<{ data: Volume }>()
const emit = defineEmits<{ zoom: [from: number, to: number] }>()

const HEIGHT = 56
const box = useTemplateRef('box')
const { width } = useElementSize(box)
// Errors stand on the baseline, where even a few are easy to see.
const levels = [
  { name: 'errors', i: 4, color: 'var(--bad-mark)' },
  { name: 'warnings', i: 3, color: 'var(--warn-mark)' },
  { name: 'others', i: 2, color: 'var(--chart-quiet)' },
] as const

const bars = computed(() => {
  const { from, to, step, rows } = props.data
  const first = Math.floor(from / step) * step
  const n = Math.ceil((to - first) / step)
  const slot = width.value / n
  const most = Math.max(1, ...rows.map((r) => r[1] + r[2] + r[3] + r[4]))
  return rows.map((r) => {
    const values = [r[4], r[3], r[1] + r[2]]
    let y = HEIGHT
    const parts = values.map((v, i) => {
      // At least 2 px: one error among thousands must stay visible.
      const h = v ? Math.max(2, (v / most) * (HEIGHT - 6)) : 0
      y -= h
      const part = { y, h: Math.max(0, h - (v ? 1 : 0)), color: levels[i]!.color }
      return part
    })
    return { t: r[0], x: ((r[0] - first) / step) * slot, w: Math.max(1, Math.min(slot - 2, 24)), slot, parts, values }
  })
})
const hover = ref<number>()
const shown = computed(() => bars.value.find((b) => b.t === hover.value))
const open = (t: number) => emit('zoom', t, t + props.data.step)
const label = (t: number) => `${props.data.to - props.data.from >= 86_400 ? `${date(t)}, ` : ''}${clock(t)}`
</script>

<template>
  <div>
    <div ref="box" class="relative" :style="{ height: `${HEIGHT}px` }">
      <svg :width="width" :height="HEIGHT" class="absolute inset-0 border-b" role="img" aria-label="Log entries over time" @pointerleave="hover = undefined">
        <g v-for="b in bars" :key="b.t" class="cursor-zoom-in" @pointerenter="hover = b.t" @click="open(b.t)">
          <rect :x="b.x" :width="b.slot" y="0" :height="HEIGHT" :fill="hover === b.t ? 'var(--accent)' : 'transparent'" />
          <rect v-for="(p, i) in b.parts" v-show="p.h" :key="i" :x="b.x + (b.slot - b.w) / 2" :width="b.w" :y="p.y" :height="p.h" :fill="p.color" rx="1" />
        </g>
      </svg>
      <div
        v-if="shown" class="bg-popover pointer-events-none absolute top-full z-20 mt-1 rounded-md border px-2.5 py-1.5 text-[12px] shadow-md"
        :style="shown.x > width / 2 ? { right: `${width - shown.x}px` } : { left: `${shown.x}px` }"
      >
        <p class="text-muted-foreground tabular-nums">{{ label(shown.t) }} – {{ clock(shown.t + data.step) }}</p>
        <p v-for="(l, i) in levels" :key="l.name" class="flex items-center gap-2">
          <span class="size-2 rounded-[2px]" :style="{ background: l.color }" /> <span class="text-muted-foreground">{{ l.name }}</span>
          <span class="ml-auto pl-3 font-medium tabular-nums">{{ count(shown.values[i]!) }}</span>
        </p>
      </div>
    </div>
    <div class="text-muted-foreground mt-1 flex justify-between text-[10.5px] tabular-nums"><span>{{ label(data.from) }}</span><span>{{ label(data.to) }}</span></div>
  </div>
</template>
