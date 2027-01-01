<script setup lang="ts">
import { ChevronRight, ExternalLink, ScrollText } from '@lucide/vue'
import { computed, ref, shallowRef, watch } from 'vue'
import AlertRow from '@/components/AlertRow.vue'
import MetricChart from '@/components/MetricChart.vue'
import PageHeader from '@/components/PageHeader.vue'
import RangePicker from '@/components/RangePicker.vue'
import StateIcon from '@/components/StateIcon.vue'
import { Button } from '@/components/ui/button'
import { api, type Detail } from '@/lib/api'
import { ago, count, duration, ms, percent, plural, seconds, shortTag, size, version, when } from '@/lib/format'
import { useRange } from '@/lib/range'
import { message, now, overview } from '@/lib/store'

const props = defineProps<{ id: string }>()
const { name, bounds, pick, zoom } = useRange()
const data = shallowRef<Detail>()
const error = ref('')

async function load() {
  const id = props.id
  try {
    const d = await api.app(id)
    if (id !== props.id) return
    data.value = d
    error.value = ''
  } catch (e) {
    if (id === props.id) error.value = message(e)
  }
}
watch(() => props.id, () => ((data.value = undefined), (error.value = '')))
watch([() => props.id, overview], load, { immediate: true })

const marks = computed(() => (data.value?.deploys ?? []).map((d) => ({ time: d.time, text: `Deployed ${shortTag(d.to)}` })))
const app = computed(() => data.value?.app)
const stats = computed(() => {
  const d = data.value
  if (!d?.app.checks.length) return []
  const check = d.app.checks.find((c) => c.fresh)
  const cert = Math.min(...d.app.checks.map((c) => c.cert_days ?? Infinity))
  return [
    { name: 'Uptime, 24 hours', value: d.uptime.day == null ? '–' : percent(d.uptime.day), bad: d.uptime.day != null && d.uptime.day < 99 },
    { name: 'Uptime, 30 days', value: d.uptime.month == null ? '–' : percent(d.uptime.month), bad: d.uptime.month != null && d.uptime.month < 99 },
    { name: 'Health check', value: check?.ms != null && check.up ? ms(check.ms) : check ? 'Failing' : 'No data', bad: check && !check.up },
    ...(Number.isFinite(cert) ? [{ name: 'Certificate', value: plural(Math.floor(cert), 'day'), bad: cert < 14 }] : []),
  ]
})
const problem = (c: Detail['app']['containers'][number]) => (!c.running ? `gone for ${duration(now.value - c.last_seen)}` : c.health === 'unhealthy' ? 'unhealthy' : '')
const hour = (t: number) => ({ from: Math.floor(t - 300), to: Math.ceil(t + 60) })
</script>

<template>
  <PageHeader>
    <nav aria-label="Breadcrumb" class="flex min-w-0 items-center gap-1.5">
      <RouterLink to="/" class="text-muted-foreground hover:text-foreground hidden sm:block">Overview</RouterLink>
      <ChevronRight class="text-muted-foreground hidden size-3.5 sm:block" aria-hidden="true" />
      <h1 class="truncate font-medium">{{ app?.name ?? id }}</h1>
      <StateIcon v-if="app" :state="app.state" />
      <a v-if="app?.host" :href="`https://${app.host}`" target="_blank" rel="noreferrer" class="text-muted-foreground hover:text-foreground ml-1" :aria-label="`Open ${app.host}`"><ExternalLink class="size-3.5" /></a>
    </nav>
    <RangePicker class="ml-auto max-sm:hidden" :name="name" :bounds="bounds" @pick="pick" />
    <Button variant="outline" size="sm" class="text-[13px] max-sm:ml-auto" as-child>
      <RouterLink :to="{ name: 'logs', query: { app: id } }"><ScrollText /> Logs</RouterLink>
    </Button>
  </PageHeader>

  <div class="flex-1 overflow-y-auto">
    <p v-if="error && !data" class="text-muted-foreground p-5">{{ error }}</p>
    <template v-if="data && app">
      <p v-if="app.reasons.length" class="px-3 pt-5 font-medium md:px-5" :class="app.state === 'down' ? 'text-bad' : 'text-warn'">{{ app.reasons.join('; ') }}</p>
      <dl v-if="stats.length" class="flex flex-wrap gap-x-10 gap-y-4 px-3 pt-5 md:px-5">
        <div v-for="s in stats" :key="s.name">
          <dt class="text-muted-foreground">{{ s.name }}</dt>
          <dd class="text-lg font-semibold tracking-tight tabular-nums" :class="s.bad && 'text-bad'">{{ s.value }}</dd>
        </div>
      </dl>

      <section v-if="app.containers.length" aria-label="Containers" class="overflow-x-auto pt-6">
        <table class="w-full text-right whitespace-nowrap tabular-nums">
          <thead class="text-muted-foreground bg-sidebar border-y text-[11.5px]">
            <tr class="h-8 *:px-3 *:font-normal md:*:first:pl-5 md:*:last:pr-5">
              <th class="text-left">Container</th><th class="text-left">Version</th><th>CPU</th><th>Memory</th><th>Limit</th><th>Running for</th><th>Restarts, 24 h</th>
            </tr>
          </thead>
          <tbody>
            <tr v-for="c in app.containers" :key="c.name" class="h-9 border-b *:px-3 md:*:first:pl-5 md:*:last:pr-5">
              <td class="text-left">{{ c.service }} <span v-if="problem(c)" :class="c.running ? 'text-warn' : 'text-bad'">{{ problem(c) }}</span></td>
              <td class="text-muted-foreground text-left font-mono text-[11.5px]" :title="c.image">{{ version(c.image) }}</td>
              <td>{{ c.cpu == null ? '–' : percent(c.cpu) }}</td>
              <td>{{ c.memory == null ? '–' : size(c.memory) }}</td>
              <td class="text-muted-foreground">{{ c.memory_limit ? size(c.memory_limit) : '–' }}</td>
              <td class="text-muted-foreground">{{ c.uptime == null ? '–' : duration(c.uptime) }}</td>
              <td :class="c.restarts ? 'text-warn' : 'text-muted-foreground'">{{ c.restarts }}</td>
            </tr>
          </tbody>
        </table>
      </section>

      <section v-if="data.operations.length" aria-labelledby="requests" class="overflow-x-auto pt-6">
        <h2 id="requests" class="px-3 pb-2 font-medium md:px-5">Requests, last 24 hours</h2>
        <table class="w-full text-right whitespace-nowrap tabular-nums">
          <thead class="text-muted-foreground bg-sidebar border-y text-[11.5px]">
            <tr class="h-8 *:px-3 *:font-normal md:*:first:pl-5 md:*:last:pr-5">
              <th class="text-left">Operation</th><th>Requests</th><th>Failed</th><th>Typical</th><th>Slowest 5%</th>
            </tr>
          </thead>
          <tbody>
            <tr v-for="o in data.operations" :key="o.name" class="hover:bg-accent/60 relative h-9 border-b *:px-3 md:*:first:pl-5 md:*:last:pr-5">
              <td class="text-left"><RouterLink :to="{ name: 'traces', query: { app: id, name: o.name } }" class="font-mono text-[11.5px] outline-none after:absolute after:inset-0">{{ o.name }}</RouterLink></td>
              <td>{{ count(o.count) }}</td>
              <td :class="o.errors ? 'text-bad' : 'text-muted-foreground'">{{ o.errors ? `${count(o.errors)} (${percent((o.errors / o.count) * 100)})` : 0 }}</td>
              <td>{{ ms(o.p50) }}</td><td>{{ ms(o.p95) }}</td>
            </tr>
          </tbody>
        </table>
      </section>

      <section class="pt-6">
        <h2 class="px-3 pb-2 font-medium md:px-5">Warnings and errors, last 24 hours</h2>
        <ul v-if="data.problems.length" class="border-t">
          <li v-for="p in data.problems" :key="p.last.id" class="hover:bg-accent/60 relative flex items-baseline gap-3 border-b px-3 py-1.5 md:px-5">
            <span class="h-3 w-[3px] shrink-0 self-center rounded-full" :class="p.last.severity >= 17 ? 'bg-bad-mark' : 'bg-warn-mark'" role="img" :aria-label="p.last.severity >= 17 ? 'Error' : 'Warning'" />
            <span class="w-10 shrink-0 text-right tabular-nums">{{ p.count }}×</span>
            <span class="text-muted-foreground hidden w-20 shrink-0 truncate sm:block">{{ p.last.service }}</span>
            <RouterLink :to="{ name: 'logs', query: { app: id, level: 'warn', ...hour(seconds(p.last.ts)) } }" class="min-w-0 flex-1 truncate font-mono text-[11.5px] outline-none after:absolute after:inset-0">{{ p.last.body.split('\n').slice(0, 2).join(' ') }}</RouterLink>
            <time class="text-muted-foreground shrink-0 tabular-nums">{{ ago(seconds(p.last.ts), now) }}</time>
          </li>
        </ul>
        <p v-else class="text-muted-foreground px-3 md:px-5">None.</p>
      </section>

      <section class="grid gap-x-8 gap-y-6 px-3 py-8 md:px-5 xl:grid-cols-2">
        <template v-if="data.metrics.includes('http.server.request.duration')">
          <MetricChart title="Requests per minute" :query="{ name: 'http.server.request.duration', app: id, agg: 'rate' }" unit="1" :scale="60" v-bind="bounds" :marks="marks" @zoom="zoom" />
          <MetricChart title="Response time, slowest 5%" :query="{ name: 'http.server.request.duration', app: id, agg: 'p95' }" v-bind="bounds" :marks="marks" @zoom="zoom" />
        </template>
        <MetricChart v-if="app.containers.length" title="CPU" :query="{ name: 'container.cpu.percent', app: id, by: 'service' }" unit="%" v-bind="bounds" :marks="marks" @zoom="zoom" />
        <MetricChart v-if="app.containers.length" title="Memory" :query="{ name: 'container.memory.usage.total', app: id, by: 'service' }" unit="By" v-bind="bounds" :marks="marks" @zoom="zoom" />
        <MetricChart v-if="app.checks.length" title="Health check response" :query="{ name: 'check.duration', app: id, by: 'url' }" v-bind="bounds" :marks="marks" @zoom="zoom" />
      </section>

      <section v-if="data.deploys.length || data.behind" class="px-3 pb-8 md:px-5">
        <h2 class="mb-2 font-medium">Deploys</h2>
        <p v-if="data.behind" class="mb-2">
          <template v-if="data.behind.commits">
            <a :href="`https://github.com/${data.behind.repo}/compare/${data.behind.running}...${data.behind.branch}`" target="_blank" rel="noreferrer" class="text-primary dark:text-ring hover:underline">{{ plural(data.behind.commits, 'commit') }}</a> on {{ data.behind.branch }} {{ data.behind.commits === 1 ? 'is' : 'are' }} not deployed.
          </template>
          <template v-else>The newest commit on {{ data.behind.branch }} is running.</template>
        </p>
        <ul class="grid w-fit grid-cols-[auto_auto_auto] gap-x-6 gap-y-1">
          <li v-for="d in data.deploys" :key="d.time + d.to" class="contents">
            <time class="text-muted-foreground tabular-nums">{{ when(d.time, now) }}</time>
            <span class="font-mono text-[11.5px]"><span class="text-muted-foreground">{{ shortTag(d.from) }} →</span> {{ shortTag(d.to) }}</span>
            <span class="text-muted-foreground">{{ d.services.join(', ') }}</span>
          </li>
        </ul>
      </section>

      <section v-if="data.alerts.length" class="pb-8">
        <h2 class="px-3 pb-2 font-medium md:px-5">Alerts</h2>
        <ul class="border-t"><AlertRow v-for="a in data.alerts" :key="a.id" :alert="a" /></ul>
      </section>
    </template>
  </div>
</template>
