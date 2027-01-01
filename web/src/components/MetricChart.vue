<script setup lang="ts">
// A titled chart that loads its own data, and again with every refresh of the overview.
import { computed, ref, shallowRef, watch } from 'vue'
import LineChart from '@/components/LineChart.vue'
import { api, type Chart, type Line, type Params } from '@/lib/api'
import { withUnit } from '@/lib/format'
import { appName, message } from '@/lib/store'

const props = defineProps<{
  title: string
  query: Params
  from: number
  to: number
  /** Instead of the metric's own unit. */
  unit?: string
  /** Multiplies the values, e.g. 100 for a share shown in percent. */
  scale?: number
  max?: number
  height?: number
  marks?: { time: number; text: string }[]
}>()
defineEmits<{ zoom: [from: number, to: number] }>()

const chart = shallowRef<Chart>()
const error = ref('')
let running: AbortController | undefined

watch(
  () => JSON.stringify([props.query, props.from, props.to]),
  async () => {
    running?.abort()
    const mine = (running = new AbortController())
    try {
      const c = await api.chart({ ...props.query, from: props.from, to: props.to }, mine.signal)
      if (mine !== running) return
      // By name, so that a line keeps its colour when the order of the values changes.
      c.lines.sort((a, b) => a.label.localeCompare(b.label))
      chart.value = c
      error.value = ''
    } catch (e) {
      if (!mine.signal.aborted) error.value = message(e)
    }
  },
  { immediate: true },
)
const format = computed(() => {
  const unit = props.unit ?? chart.value?.unit ?? ''
  const rate = chart.value?.agg === 'rate'
  return withUnit(rate && unit === 'By' ? 'By/s' : rate && props.unit === undefined ? '1/s' : unit)
})
const lines = computed<Line[]>(() => {
  const k = props.scale ?? 1
  const name = (l: Line) => (props.query.by === 'app' ? appName(l.label) : l.label)
  return (chart.value?.lines ?? []).map((l) => ({ label: name(l), points: l.points.map(([t, v]) => [t, v * k] as [number, number]) }))
})
</script>

<template>
  <figure class="min-w-0">
    <figcaption class="mb-1.5 flex items-baseline gap-2">
      <span class="font-medium">{{ title }}</span>
      <span v-if="chart?.hidden" class="text-muted-foreground">{{ chart.hidden }} smaller not shown</span>
      <span v-if="error" class="text-bad truncate">{{ error }}</span>
    </figcaption>
    <LineChart
      v-if="chart" :lines="lines" :from="chart.from" :to="chart.to" :step="chart.step" :format="format" :label="title" :max="max" :bytes="(unit ?? chart.unit) === 'By'" :height="height" :marks="marks"
      @zoom="(a, b) => $emit('zoom', a, b)"
    />
    <div v-else :style="{ height: `${height ?? 150}px` }" />
  </figure>
</template>
