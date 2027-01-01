<script setup lang="ts">
import { ChevronRight, CircleX } from '@lucide/vue'
import { computed, ref, shallowRef, watch } from 'vue'
import LogRow from '@/components/LogRow.vue'
import PageHeader from '@/components/PageHeader.vue'
import { api, type Entry, type Span } from '@/lib/api'
import { dateTime, ms, plural } from '@/lib/format'
import { appName, message } from '@/lib/store'
import { waterfall } from '@/lib/waterfall'

const props = defineProps<{ trace: string }>()
const data = shallowRef<{ spans: Span[]; logs: Entry[] }>()
const error = ref('')
const selected = ref('')
const opened = ref(new Set<number>())

watch(
  () => props.trace,
  async (id) => {
    data.value = undefined
    error.value = ''
    selected.value = ''
    try {
      data.value = await api.trace(id)
    } catch (e) {
      error.value = message(e)
    }
  },
  { immediate: true },
)
const tree = computed(() => waterfall(data.value?.spans ?? []))
const root = computed(() => tree.value.rows[0]?.span)
// Apps keep a colour by their order of appearance.
const names = computed(() => [...new Set(tree.value.rows.map((r) => r.span.service || r.span.app))])
const color = (s: Span) => `var(--chart-${(names.value.indexOf(s.service || s.app) % 8) + 1})`
const kinds = ['', 'internal', 'server', 'client', 'producer', 'consumer']
const show = (v: unknown) => (typeof v === 'string' ? v : JSON.stringify(v))
const toggle = (id: number) => {
  const s = new Set(opened.value)
  if (!s.delete(id)) s.add(id)
  opened.value = s
}
const marks = computed(() => [0, 0.25, 0.5, 0.75, 1].map((f) => ({ f, text: ms(tree.value.total * f) })))
</script>

<template>
  <PageHeader>
    <nav aria-label="Breadcrumb" class="flex min-w-0 items-center gap-1.5">
      <RouterLink to="/traces" class="text-muted-foreground hover:text-foreground">Traces</RouterLink>
      <ChevronRight class="text-muted-foreground size-3.5 shrink-0" aria-hidden="true" />
      <h1 class="truncate font-mono text-[12px] font-medium">{{ root?.name ?? trace }}</h1>
    </nav>
  </PageHeader>
  <div class="flex-1 overflow-y-auto pb-8">
    <p v-if="error" class="text-muted-foreground p-5">{{ error }}</p>
    <template v-if="data">
      <div v-if="root" class="flex flex-wrap items-baseline gap-x-5 gap-y-1 px-3 py-5 md:px-5">
        <span class="text-lg font-semibold tracking-tight tabular-nums">{{ ms(tree.total) }}</span>
        <span class="text-muted-foreground">{{ plural(tree.rows.length, 'step') }} · {{ dateTime(Number(tree.start / 1000000n) / 1000) }}</span>
        <ul class="flex flex-wrap gap-x-4">
          <li v-for="(n, i) in names" :key="n" class="flex items-center gap-1.5"><span class="size-2 rounded-[2px]" :style="{ background: `var(--chart-${(i % 8) + 1})` }" /> {{ n }}</li>
        </ul>
      </div>

      <div v-if="root" role="list" aria-label="Steps">
        <div class="text-muted-foreground bg-sidebar flex h-7 items-center border-y text-[10.5px] tabular-nums" aria-hidden="true">
          <span class="w-2/5 shrink-0 pl-3 md:pl-5">Step</span>
          <span class="relative mr-16 h-full flex-1"><span v-for="m in marks" :key="m.f" class="absolute top-0 leading-7 whitespace-nowrap" :class="[m.f && '-translate-x-1/2', m.f % 0.5 && 'max-sm:hidden']" :style="{ left: `${m.f * 100}%` }">{{ m.text }}</span></span>
        </div>
        <div v-for="r in tree.rows" :key="r.span.id" role="listitem" class="border-b border-transparent" :class="selected === r.span.id && 'bg-accent/50 border-border!'">
          <button type="button" :aria-expanded="selected === r.span.id" class="hover:bg-accent/60 focus-visible:ring-ring/60 flex h-7 w-full items-center text-left outline-none focus-visible:ring-2 focus-visible:ring-inset" @click="selected = selected === r.span.id ? '' : r.span.id">
            <span class="flex w-2/5 shrink-0 items-center gap-2 pr-3 pl-3 md:pl-5">
              <span class="h-3.5 w-[3px] shrink-0 rounded-full" :style="{ background: color(r.span), marginLeft: `${Math.min(r.depth, 12) * 14}px` }" />
              <span class="truncate font-mono text-[11.5px]" :class="r.span.error && 'text-bad'">{{ r.span.name }}</span>
              <CircleX v-if="r.span.error" class="text-bad-mark size-3.5 shrink-0" role="img" aria-label="Failed" />
            </span>
            <span class="relative mr-16 h-full flex-1">
              <span class="absolute top-2 h-3 min-w-0.5 rounded-[3px]" :style="{ left: `${(r.offset / tree.total) * 100}%`, width: `${(r.span.ms / tree.total) * 100}%`, background: color(r.span) }" />
              <!-- Beside the bar, or before it when there is no room behind it. -->
              <span class="text-muted-foreground absolute top-1 text-[11px] whitespace-nowrap tabular-nums" :style="{ left: `calc(${((r.offset + r.span.ms) / tree.total) * 100}% + 6px)` }">{{ ms(r.span.ms) }}</span>
            </span>
          </button>
          <div v-if="selected === r.span.id" class="flex flex-col gap-3 px-3 pt-1 pb-4 md:px-5">
            <p v-if="r.span.message" class="text-bad">{{ r.span.message }}</p>
            <p class="text-muted-foreground">
              {{ [kinds[r.span.kind], r.span.service, r.span.resource['service.version']].filter(Boolean).join(' · ') }} · starts after {{ ms(r.offset) }}
            </p>
            <dl v-if="Object.keys(r.span.attrs).length" class="grid grid-cols-[minmax(0,auto)_minmax(0,1fr)] gap-x-4 font-mono text-[11.5px]">
              <template v-for="(v, k) in r.span.attrs" :key="k"><dt class="text-muted-foreground truncate py-0.5">{{ k }}</dt><dd class="py-0.5 whitespace-pre-wrap [overflow-wrap:anywhere]">{{ show(v) }}</dd></template>
            </dl>
            <div v-for="(e, i) in r.span.events" :key="i">
              <p>{{ e.name }} <span class="text-muted-foreground">after {{ ms(Number(BigInt(e.ts) - tree.start) / 1e6) }}</span></p>
              <pre v-for="(v, k) in e.attrs" :key="k" class="text-muted-foreground max-h-72 overflow-auto font-mono text-[11.5px] whitespace-pre-wrap [overflow-wrap:anywhere]">{{ k }}: {{ show(v) }}</pre>
            </div>
          </div>
        </div>
      </div>

      <section v-if="data.logs.length" class="pt-7">
        <h2 class="px-3 pb-2 font-medium md:px-5">Logs</h2>
        <ul class="border-t pt-1"><LogRow v-for="e in data.logs" :key="e.id" :entry="e" :open="opened.has(e.id)" show-app :show-date="false" @toggle="toggle(e.id)" @filter="(q) => $router.push({ name: 'logs', query: { q } })" /></ul>
      </section>
      <p v-else class="text-muted-foreground px-3 pt-6 md:px-5">No app logged anything during this trace.</p>
      <p v-if="root" class="text-muted-foreground px-3 pt-6 font-mono text-[11px] md:px-5" :title="appName(root.app)">{{ trace }}</p>
    </template>
  </div>
</template>
