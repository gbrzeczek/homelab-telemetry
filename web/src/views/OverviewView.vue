<script setup lang="ts">
import { computed } from 'vue'
import AlertRow from '@/components/AlertRow.vue'
import MetricChart from '@/components/MetricChart.vue'
import PageHeader from '@/components/PageHeader.vue'
import RangePicker from '@/components/RangePicker.vue'
import StateIcon from '@/components/StateIcon.vue'
import type { App } from '@/lib/api'
import { ago, count, ms, percent, shortTag, size } from '@/lib/format'
import { useRange } from '@/lib/range'
import { active, appName, apps, now, others, overview } from '@/lib/store'

const { name, bounds, pick, zoom } = useRange()
const down = computed(() => apps.value.filter((a) => a.state === 'down').length)
const warning = computed(() => apps.value.filter((a) => a.state === 'warning').length)
const headline = computed(() => {
  if (!apps.value.length) return 'No apps yet'
  if (down.value) return `${down.value} of ${apps.value.length} apps ${down.value === 1 ? 'is' : 'are'} down`
  if (warning.value) return `Every app is up, but ${warning.value} ${warning.value === 1 ? 'needs' : 'need'} attention`
  return 'Every app is up'
})
const host = computed(() => {
  const h = overview.value?.host
  if (!h) return []
  return [
    { name: 'CPU', value: h.cpu, text: percent, note: h.load != null ? `Load ${h.load.toFixed(2)} on ${h.cores} cores` : '' },
    { name: 'Memory', value: h.memory, text: percent, note: h.memory_total ? `of ${size(h.memory_total)}` : '' },
    { name: 'Disk', value: h.disk, text: percent, note: h.disk_free != null ? `${size(h.disk_free)} free` : '' },
  ]
})
const total = (a: App, key: 'cpu' | 'memory') => {
  const list = a.containers.map((c) => c[key]).filter((v) => v != null)
  return list.length ? list.reduce((x, y) => x + y, 0) : undefined
}
const response = (a: App) => a.checks.find((c) => c.fresh && c.up)?.ms
const cell = 'text-muted-foreground hidden text-right tabular-nums lg:block'
const grid = 'grid grid-cols-[1rem_minmax(0,1fr)_auto] items-center gap-x-3 px-3 md:px-5 lg:grid-cols-[1rem_minmax(0,1fr)_6rem_6rem_6rem_7rem]'
</script>

<template>
  <PageHeader>
    <h1 class="font-medium">Overview</h1>
    <RangePicker class="ml-auto" :name="name" :bounds="bounds" @pick="pick" />
  </PageHeader>
  <div v-if="overview" class="flex-1 overflow-y-auto">
    <section class="px-3 py-5 md:px-5">
      <p class="text-lg font-semibold tracking-tight">{{ headline }}</p>
      <dl class="mt-3 flex flex-wrap gap-x-10 gap-y-3">
        <div v-for="h in host" :key="h.name">
          <dt class="text-muted-foreground">{{ h.name }}</dt>
          <dd><span class="text-lg font-semibold tracking-tight tabular-nums">{{ h.value == null ? '–' : h.text(h.value) }}</span> <span class="text-muted-foreground">{{ h.note }}</span></dd>
        </div>
      </dl>
    </section>

    <section v-if="active.length" aria-label="Active alerts" class="mb-5">
      <ul class="border-t"><AlertRow v-for="a in active" :key="a.id" :alert="a" /></ul>
    </section>

    <section v-for="group in [{ name: 'App', list: apps }, { name: 'Other containers', list: others }]" v-show="group.list.length" :key="group.name" class="mb-6">
      <div :class="grid" class="text-muted-foreground bg-sidebar hidden h-8 border-y text-[11.5px] lg:grid" aria-hidden="true">
        <span class="col-span-2">{{ group.name }}</span><span class="text-right">Response</span><span class="text-right">CPU</span><span class="text-right">Memory</span><span class="text-right">Errors, last hour</span>
      </div>
      <ul class="border-t lg:border-t-0">
        <li v-for="a in group.list" :key="a.id" :class="grid" class="hover:bg-accent/60 relative border-b py-2 lg:h-10 lg:py-0">
          <StateIcon :state="a.state" />
          <div class="min-w-0 items-baseline gap-2.5 lg:flex">
            <!-- The link covers the row. -->
            <RouterLink :to="{ name: 'app', params: { id: a.id } }" class="focus-visible:after:ring-ring/60 block truncate font-medium outline-none after:absolute after:inset-0 focus-visible:after:ring-2 focus-visible:after:ring-inset lg:shrink-0">{{ a.name }}</RouterLink>
            <p v-if="a.reasons.length" class="truncate" :class="a.state === 'down' ? 'text-bad' : 'text-warn'">{{ a.reasons.join('; ') }}</p>
          </div>
          <span :class="cell">{{ response(a) != null ? ms(response(a)!) : '' }}</span>
          <span :class="cell">{{ total(a, 'cpu') != null ? percent(total(a, 'cpu')!) : '' }}</span>
          <span :class="cell">{{ total(a, 'memory') != null ? size(total(a, 'memory')!) : '' }}</span>
          <span class="text-right tabular-nums" :class="a.errors ? '' : 'text-muted-foreground hidden lg:block'">{{ count(a.errors) }}<span class="text-muted-foreground lg:hidden"> errors</span></span>
        </li>
      </ul>
    </section>

    <section v-if="overview.deploys.length" class="px-3 pb-7 md:px-5">
      <h2 class="mb-1.5 font-medium">Latest deploys</h2>
      <ul class="flex flex-wrap gap-x-8 gap-y-1">
        <li v-for="d in overview.deploys" :key="d.app + d.time">
          <RouterLink :to="{ name: 'app', params: { id: d.app } }" class="hover:underline">{{ appName(d.app) }}</RouterLink>
          {{ ' ' }}<span class="text-muted-foreground"><span class="font-mono text-[11.5px]">{{ shortTag(d.to) }}</span>, {{ ago(d.time, now) }}</span>
        </li>
      </ul>
    </section>

    <section aria-label="Server" class="grid gap-x-8 gap-y-6 px-3 pb-8 md:px-5 xl:grid-cols-2">
      <MetricChart title="CPU by app" :query="{ name: 'container.cpu.percent', by: 'app' }" unit="%" v-bind="bounds" @zoom="zoom" />
      <MetricChart title="Memory by app" :query="{ name: 'container.memory.usage.total', by: 'app' }" unit="By" v-bind="bounds" @zoom="zoom" />
      <MetricChart title="Server memory in use" :query="{ name: 'system.memory.utilization', labels: '{&quot;state&quot;:&quot;used&quot;}' }" unit="%" :scale="100" :max="100" v-bind="bounds" @zoom="zoom" />
      <MetricChart title="Network" :query="{ name: 'system.network.io', by: 'direction' }" unit="By" v-bind="bounds" @zoom="zoom" />
    </section>
  </div>
</template>
