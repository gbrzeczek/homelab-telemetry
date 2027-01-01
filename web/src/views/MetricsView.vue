<script setup lang="ts">
// Any metric that arrives, for the questions that the other pages don't answer.
import { Search } from '@lucide/vue'
import { computed, ref, shallowRef, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import MetricChart from '@/components/MetricChart.vue'
import PageHeader from '@/components/PageHeader.vue'
import RangePicker from '@/components/RangePicker.vue'
import { api, type Metric } from '@/lib/api'
import { useRange } from '@/lib/range'
import { appName, message } from '@/lib/store'

const route = useRoute()
const router = useRouter()
const { name: rangeName, bounds, pick, zoom } = useRange()
const param = (key: string) => computed({
  get: () => (typeof route.query[key] === 'string' ? (route.query[key] as string) : ''),
  set: (v) => void router.replace({ query: { ...route.query, [key]: v || undefined } }),
})
const metric = param('metric')
const app = param('app')
const by = param('by')
const agg = param('agg')

const all = shallowRef<Metric[]>([])
const error = ref('')
api.metrics().then((m) => (all.value = m), (e) => (error.value = message(e)))

const find = ref('')
const list = computed(() => all.value.filter((m) => m.name.toLowerCase().includes(find.value.trim().toLowerCase())))
const chosen = computed(() => all.value.find((m) => m.name === metric.value))
const choose = (m: Metric) => router.replace({ query: { ...route.query, metric: m.name, by: undefined, agg: undefined, app: m.apps.includes(app.value) ? app.value : undefined } })
watch(all, (m) => !metric.value && m.length && choose(m.find((x) => x.name === 'http.server.request.duration') ?? m[0]!))

const aggs = { gauge: [['', 'Sum'], ['avg', 'Average'], ['max', 'Highest']], counter: [['', 'Per second'], ['total', 'Per step']], histogram: [['', 'Slowest 5%'], ['p50', 'Typical'], ['p99', 'Slowest 1%'], ['avg', 'Average'], ['rate', 'Per second']] } as const
const groups = computed(() => [['', 'One line'], ...(app.value ? [] : [['app', 'By app']]), ['service', 'By service'], ...(chosen.value?.labels ?? []).map((l) => [l, `By ${l}`])] as [string, string][])
const query = computed(() => ({ name: metric.value, app: app.value, by: by.value, agg: agg.value }))
const field = 'border-input bg-background dark:bg-input/30 focus-visible:ring-ring/50 h-8 max-w-64 rounded-md border px-2 outline-none focus-visible:ring-3'
</script>

<template>
  <PageHeader>
    <h1 class="font-medium">Metrics</h1>
    <RangePicker class="ml-auto" :name="rangeName" :bounds="bounds" @pick="pick" />
  </PageHeader>
  <div class="flex min-h-0 flex-1 max-md:flex-col">
    <div class="flex shrink-0 flex-col border-r max-md:max-h-56 max-md:border-b md:w-80">
      <div class="relative border-b p-2">
        <Search class="text-muted-foreground pointer-events-none absolute top-4 left-4.5 size-4" aria-hidden="true" />
        <input v-model="find" type="text" spellcheck="false" aria-label="Find a metric" placeholder="Find a metric" :class="field" class="w-full max-w-none pl-8.5" />
      </div>
      <p v-if="error" class="text-bad p-3">{{ error }}</p>
      <ul class="flex-1 overflow-y-auto p-2">
        <li v-for="m in list" :key="m.name + m.kind">
          <button type="button" :aria-pressed="m.name === metric" :title="m.name" class="text-muted-foreground hover:bg-accent hover:text-foreground aria-pressed:bg-accent aria-pressed:text-foreground focus-visible:ring-ring/60 w-full truncate rounded-md px-2 py-1 text-left font-mono text-[11.5px] outline-none focus-visible:ring-2" @click="choose(m)">{{ m.name }}</button>
        </li>
      </ul>
    </div>
    <div class="min-w-0 flex-1 overflow-y-auto p-3 md:p-5">
      <template v-if="chosen">
        <div class="mb-5 flex flex-wrap gap-2">
          <select v-model="app" aria-label="App" :class="field">
            <option value="">All apps</option>
            <option v-for="a in chosen.apps" :key="a" :value="a">{{ appName(a) }}</option>
          </select>
          <select v-model="by" aria-label="Lines" :class="field"><option v-for="[v, text] in groups" :key="v" :value="v">{{ text }}</option></select>
          <select v-model="agg" aria-label="Value" :class="field"><option v-for="[v, text] in aggs[chosen.kind]" :key="v" :value="v">{{ text }}</option></select>
        </div>
        <MetricChart :title="chosen.name" :query="query" :height="320" v-bind="bounds" @zoom="zoom" />
      </template>
      <p v-else-if="!error && !all.length" class="text-muted-foreground">No metrics yet.</p>
    </div>
  </div>
</template>
