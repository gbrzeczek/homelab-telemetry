<script setup lang="ts">
import { refDebounced } from '@vueuse/core'
import { CircleX, Search, X } from '@lucide/vue'
import { computed, onUnmounted, ref, shallowRef, useTemplateRef, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import PageHeader from '@/components/PageHeader.vue'
import RangePicker from '@/components/RangePicker.vue'
import { Button } from '@/components/ui/button'
import { api, type Trace } from '@/lib/api'
import { dateTime, ms, plural, when } from '@/lib/format'
import { useKeys } from '@/lib/keys'
import { ranges, useRange } from '@/lib/range'
import { appName, apps, message, now, others } from '@/lib/store'

const route = useRoute()
const router = useRouter()
const { name: rangeName, bounds, pick } = useRange()

const param = (key: string) => computed({
  get: () => (typeof route.query[key] === 'string' ? (route.query[key] as string) : ''),
  set: (v) => void router.replace({ query: { ...route.query, [key]: v || undefined } }),
})
const app = param('app')
const operation = param('name')
const q = param('q')
const show = param('show')

const input = useTemplateRef('input')
const typed = ref(q.value)
const settled = refDebounced(typed, 250)
watch(settled, (v) => v !== q.value && (q.value = v))
watch(q, (v) => v !== typed.value && (typed.value = v))
useKeys({ '/': () => input.value?.focus() })

const traces = shallowRef<Trace[]>([])
const next = ref<string | null>(null)
const error = ref('')
const loading = ref(false)
let running: AbortController | undefined

const search = computed(() => ({ app: app.value, name: operation.value, q: q.value, errors: show.value === 'failed' ? 'true' : undefined, sort: show.value === 'slow' ? 'slow' : undefined }))
async function load(more = false) {
  if (!more) running?.abort()
  const mine = more && running ? running : (running = new AbortController())
  loading.value = true
  const range = rangeName.value === 'custom' ? bounds.value : { from: Math.ceil(Date.now() / 1000) - ranges[rangeName.value], to: undefined }
  try {
    const list = await api.traces({ ...search.value, ...range, before: more ? (next.value ?? undefined) : undefined }, mine.signal)
    if (mine !== running) return
    traces.value = more ? [...traces.value, ...list.traces] : list.traces
    next.value = list.next
    error.value = ''
  } catch (e) {
    if (!mine.signal.aborted) error.value = message(e)
  } finally {
    if (mine === running) loading.value = false
  }
}
watch([search, rangeName, () => route.query.from, () => route.query.to], () => load(), { immediate: true, deep: true })
onUnmounted(() => running?.abort())

const longest = computed(() => Math.max(...traces.value.map((t) => t.ms), 0.001))
const shows = [['', 'Recent'], ['slow', 'Slowest'], ['failed', 'Failed']] as const
const field = 'border-input bg-background dark:bg-input/30 focus-visible:ring-ring/50 h-8 rounded-md border px-2 outline-none focus-visible:ring-3'
const grid = 'grid grid-cols-[1rem_minmax(0,1fr)_auto] items-center gap-x-3 px-3 md:px-5 lg:grid-cols-[1rem_8rem_minmax(0,1fr)_3.5rem_5rem_16rem_8rem]'
</script>

<template>
  <PageHeader>
    <h1 class="font-medium">Traces</h1>
    <RangePicker class="ml-auto" :name="rangeName" :bounds="bounds" max="7d" @pick="pick" />
  </PageHeader>
  <div class="flex flex-wrap items-center gap-2 border-b px-3 py-3 md:px-5">
    <div class="relative min-w-52 flex-1">
      <Search class="text-muted-foreground pointer-events-none absolute top-2 left-2.5 size-4" aria-hidden="true" />
      <input
        ref="input" v-model="typed" type="text" spellcheck="false" autocapitalize="off" autocomplete="off" aria-label="Search the traces"
        placeholder="Part of the name, http.response.status_code=404" :class="field" class="w-full pr-8 pl-8.5 font-mono text-[12px]"
        @keydown.esc="typed ? (typed = '') : input?.blur()"
      />
      <button v-if="typed" type="button" aria-label="Clear" class="text-muted-foreground hover:text-foreground absolute top-2 right-2" @click="((typed = ''), input?.focus())"><X class="size-4" /></button>
    </div>
    <span v-if="operation" class="bg-accent flex h-8 items-center gap-1.5 rounded-md pr-1.5 pl-2.5 font-mono text-[12px]">
      {{ operation }} <button type="button" aria-label="Show every operation" class="text-muted-foreground hover:text-foreground" @click="operation = ''"><X class="size-3.5" /></button>
    </span>
    <select v-model="app" aria-label="App" :class="field">
      <option value="">All apps</option>
      <option v-for="a in [...apps, ...others]" :key="a.id" :value="a.id">{{ a.name }}</option>
    </select>
    <div class="flex gap-0.5" role="group" aria-label="Show">
      <button v-for="[v, text] in shows" :key="v" type="button" :aria-pressed="show === v" class="text-muted-foreground hover:text-foreground aria-pressed:bg-accent aria-pressed:text-foreground focus-visible:ring-ring/60 h-7 rounded-md px-2 outline-none focus-visible:ring-2" @click="show = v">{{ text }}</button>
    </div>
  </div>

  <div class="flex-1 overflow-y-auto" :aria-busy="loading">
    <p v-if="error" class="text-bad px-3 py-3 md:px-5">{{ error }}</p>
    <p v-else-if="!traces.length && !loading" class="text-muted-foreground px-3 py-3 md:px-5">No traces match in this time range.</p>
    <ul :class="loading && 'opacity-60'">
      <li v-for="t in traces" :key="t.trace + t.span" :class="grid" class="hover:bg-accent/60 relative min-h-9 border-b py-1.5 lg:py-0">
        <CircleX v-if="t.error" class="text-bad-mark size-4" role="img" aria-label="Failed" />
        <span v-else-if="t.errors" class="bg-warn-mark mx-auto size-2 rounded-full" role="img" aria-label="A step failed" title="A step failed" />
        <span v-else class="bg-chart-quiet mx-auto size-2 rounded-full" role="img" aria-label="OK" />
        <span class="text-muted-foreground hidden truncate lg:block">{{ appName(t.app) }}</span>
        <RouterLink :to="{ name: 'trace', params: { trace: t.trace } }" class="focus-visible:after:ring-ring/60 truncate font-mono text-[11.5px] outline-none after:absolute after:inset-0 focus-visible:after:ring-2 focus-visible:after:ring-inset">{{ t.name }}</RouterLink>
        <span class="hidden text-right tabular-nums lg:block" :class="(t.status ?? 0) >= 500 ? 'text-bad' : 'text-muted-foreground'">{{ t.status }}</span>
        <span class="text-muted-foreground hidden text-right tabular-nums lg:block">{{ plural(t.spans, 'step') }}</span>
        <span class="flex items-center justify-end gap-2 tabular-nums lg:justify-start">
          <span class="hidden h-1.5 flex-1 lg:block"><span class="block h-full min-w-0.5 rounded-full" :class="t.error ? 'bg-bad-mark' : 'bg-primary/70'" :style="{ width: `${(t.ms / longest) * 100}%` }" /></span>
          <span class="lg:w-16 lg:text-right">{{ ms(t.ms) }}</span>
        </span>
        <time class="text-muted-foreground hidden text-right tabular-nums lg:block" :title="dateTime(t.start)">{{ when(t.start, now) }}</time>
      </li>
    </ul>
    <div v-if="next" class="px-3 py-4 md:px-5"><Button variant="outline" size="sm" @click="load(true)">Show more</Button></div>
  </div>
</template>
