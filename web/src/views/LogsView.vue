<script setup lang="ts">
import { refDebounced } from '@vueuse/core'
import { Pause, Play, Search, X } from '@lucide/vue'
import { computed, onUnmounted, ref, shallowRef, useTemplateRef, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import LogRow from '@/components/LogRow.vue'
import PageHeader from '@/components/PageHeader.vue'
import RangePicker from '@/components/RangePicker.vue'
import VolumeChart from '@/components/VolumeChart.vue'
import { Button } from '@/components/ui/button'
import { api, type Entry, type Volume } from '@/lib/api'
import { useKeys } from '@/lib/keys'
import { ranges, useRange } from '@/lib/range'
import { apps, message, others, overview } from '@/lib/store'

const route = useRoute()
const router = useRouter()
const { name, bounds, pick, zoom } = useRange()

// The address holds the whole search, so that it can be shared and "back" works.
const param = (key: string) => computed({
  get: () => (typeof route.query[key] === 'string' ? (route.query[key] as string) : ''),
  set: (v) => void router.replace({ query: { ...route.query, [key]: v || undefined } }),
})
const app = param('app')
const service = param('service')
const level = param('level')
const q = param('q')

const input = useTemplateRef('input')
const typed = ref(q.value)
const settled = refDebounced(typed, 250)
watch(settled, (v) => v !== q.value && (q.value = v))
watch(q, (v) => v !== typed.value && (typed.value = v))
useKeys({ '/': () => input.value?.focus() })

const entries = shallowRef<Entry[]>([])
const next = ref<string | null>(null)
const volume = shallowRef<Volume>()
const error = ref('')
const loading = ref(false)
const opened = ref(new Set<number>())
const live = ref(false)
let newest = 0
let running: AbortController | undefined

const search = computed(() => ({ app: app.value, service: service.value, level: level.value, q: q.value }))
function range() {
  // Not bounds.value: that moves with the clock, and would reload the list all the time.
  if (name.value === 'custom') return { from: bounds.value.from, to: bounds.value.to }
  const to = Math.ceil(Date.now() / 1000)
  return { from: to - ranges[name.value], to: undefined }
}

async function load() {
  running?.abort()
  const mine = (running = new AbortController())
  loading.value = true
  try {
    const r = range()
    const [list, v] = await Promise.all([api.logs({ ...search.value, ...r }, mine.signal), api.volume({ ...search.value, ...r }, mine.signal)])
    if (mine !== running) return
    entries.value = list.entries
    next.value = list.next
    newest = list.newest
    volume.value = v
    opened.value = new Set()
    error.value = ''
  } catch (e) {
    if (!mine.signal.aborted) error.value = message(e)
  } finally {
    if (mine === running) loading.value = false
  }
}
watch([search, name, () => route.query.from, () => route.query.to], load, { immediate: true, deep: true })

async function older() {
  const mine = running
  try {
    const list = await api.logs({ ...search.value, ...range(), before: next.value ?? undefined }, mine?.signal)
    if (mine !== running) return
    entries.value = [...entries.value, ...list.entries]
    next.value = list.next
  } catch (e) {
    if (!mine?.signal.aborted) error.value = message(e)
  }
}

// Following: ask for what came after the newest entry, every two seconds.
let timer: ReturnType<typeof setTimeout> | undefined
async function follow() {
  clearTimeout(timer)
  const mine = running
  try {
    const list = await api.logs({ ...search.value, after: newest }, mine?.signal)
    if (mine === running && live.value) {
      // A full page has more behind it; otherwise skip what the filter left out.
      newest = list.next ? list.entries.at(-1)!.id : list.newest
      if (list.entries.length) entries.value = [...list.entries.reverse(), ...entries.value].slice(0, 2000)
    }
  } catch {
    // Shown at the top of the page by the overview's refresh.
  }
  if (live.value) timer = setTimeout(follow, document.hidden ? 10_000 : 2000)
}
watch(live, async (on) => {
  clearTimeout(timer)
  if (!on) return
  if (name.value === 'custom') await pick('1h')
  await load()
  void follow()
})
watch(name, (n) => n === 'custom' && (live.value = false))
onUnmounted(() => {
  live.value = false
  clearTimeout(timer)
  running?.abort()
})

const toggle = (id: number) => {
  const s = new Set(opened.value)
  if (!s.delete(id)) s.add(id)
  opened.value = s
}
const add = (term: string) => (q.value = [q.value, term].filter(Boolean).join(' '))
const services = computed(() => overview.value?.apps.find((a) => a.id === app.value)?.services ?? [])
const levels = [['', 'All'], ['warn', 'Warnings'], ['error', 'Errors']] as const
const field = 'border-input bg-background dark:bg-input/30 focus-visible:ring-ring/50 h-8 rounded-md border px-2 outline-none focus-visible:ring-3'
</script>

<template>
  <PageHeader>
    <h1 class="font-medium">Logs</h1>
    <RangePicker class="ml-auto" :name="name" :bounds="bounds" max="30d" @pick="pick" />
  </PageHeader>
  <div class="flex flex-wrap items-center gap-2 px-3 pt-3 md:px-5">
    <div class="relative min-w-52 flex-1">
      <Search class="text-muted-foreground pointer-events-none absolute top-2 left-2.5 size-4" aria-hidden="true" />
      <input
        ref="input" v-model="typed" type="text" spellcheck="false" autocapitalize="off" autocomplete="off" aria-label="Search the logs"
        placeholder="Words, &quot;a phrase&quot;, -without, status=500" :class="field" class="w-full pr-8 pl-8.5 font-mono text-[12px]"
        @keydown.esc="typed ? (typed = '') : input?.blur()"
      />
      <button v-if="typed" type="button" aria-label="Clear" class="text-muted-foreground hover:text-foreground absolute top-2 right-2" @click="((typed = ''), input?.focus())"><X class="size-4" /></button>
    </div>
    <select v-model="app" aria-label="App" :class="field" @change="service = ''">
      <option value="">All apps</option>
      <option v-for="a in [...apps, ...others]" :key="a.id" :value="a.id">{{ a.name }}</option>
    </select>
    <select v-if="services.length > 1" v-model="service" aria-label="Service" :class="field">
      <option value="">All services</option>
      <option v-for="s in services" :key="s" :value="s">{{ s }}</option>
    </select>
    <div class="flex gap-0.5" role="group" aria-label="Level">
      <button v-for="[v, text] in levels" :key="v" type="button" :aria-pressed="level === v" class="text-muted-foreground hover:text-foreground aria-pressed:bg-accent aria-pressed:text-foreground focus-visible:ring-ring/60 h-7 rounded-md px-2 outline-none focus-visible:ring-2" @click="level = v">{{ text }}</button>
    </div>
    <Button :variant="live ? 'default' : 'outline'" size="sm" class="text-[13px]" :aria-pressed="live" @click="live = !live">
      <Pause v-if="live" /><Play v-else /> {{ live ? 'Following' : 'Follow' }}
    </Button>
  </div>

  <div class="px-3 pt-4 pb-2 md:px-5"><VolumeChart v-if="volume" :data="volume" @zoom="zoom" /></div>

  <div class="flex-1 overflow-y-auto border-t pt-1" :aria-busy="loading">
    <p v-if="error" class="text-bad px-3 py-3 md:px-5">{{ error }}</p>
    <p v-else-if="!entries.length && !loading" class="text-muted-foreground px-3 py-3 md:px-5">Nothing matches in this time range.</p>
    <ul :class="loading && 'opacity-60'">
      <LogRow v-for="e in entries" :key="e.id" :entry="e" :open="opened.has(e.id)" :show-app="!app" :show-date="bounds.to - bounds.from > 86_400" @toggle="toggle(e.id)" @filter="add">
        <RouterLink v-if="e.trace" :to="{ name: 'trace', params: { trace: e.trace } }" class="text-primary dark:text-ring w-fit font-medium hover:underline">Open the trace</RouterLink>
      </LogRow>
    </ul>
    <div v-if="next" class="px-3 py-4 md:px-5"><Button variant="outline" size="sm" @click="older">Show older</Button></div>
  </div>
</template>
