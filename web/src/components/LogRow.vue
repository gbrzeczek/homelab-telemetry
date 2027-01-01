<script setup lang="ts">
import { ChevronRight } from '@lucide/vue'
import { computed } from 'vue'
import type { Entry } from '@/lib/api'
import { clockSeconds, date, dateTime, level, seconds } from '@/lib/format'
import { appName } from '@/lib/store'

const props = defineProps<{ entry: Entry; open: boolean; showApp: boolean; showDate: boolean }>()
defineEmits<{ toggle: []; filter: [term: string] }>()

const time = computed(() => seconds(props.entry.ts))
const lvl = computed(() => level(props.entry.severity))
const mark = { debug: 'bg-chart-quiet/50', info: 'bg-chart-quiet', warn: 'bg-warn-mark', error: 'bg-bad-mark' }
const show = (v: unknown) => (typeof v === 'string' ? v : JSON.stringify(v))
const attrs = computed(() => Object.entries(props.entry.attrs))
/** Fields that the search can match exactly. */
const term = (k: string, v: unknown) => (typeof v === 'object' || /["\s]/.test(k + show(v)) ? '' : `${k}=${show(v)}`)
const source = computed(() => {
  const { app, service } = props.entry
  return [props.showApp && appName(app), service !== app && service].filter(Boolean).join('/')
})
</script>

<template>
  <li class="border-b border-transparent" :class="open && 'bg-accent/50 border-border!'">
    <button type="button" :aria-expanded="open" class="hover:bg-accent/60 focus-visible:ring-ring/60 flex w-full items-start gap-2.5 px-3 py-[3px] text-left outline-none focus-visible:ring-2 focus-visible:ring-inset md:px-5" @click="$emit('toggle')">
      <span class="mt-[3px] h-3.5 w-[3px] shrink-0 rounded-full" :class="mark[lvl]" role="img" :aria-label="lvl" />
      <time class="text-muted-foreground shrink-0 font-mono text-[11.5px] tabular-nums" :title="dateTime(time)">{{ showDate ? `${date(time)} ` : '' }}{{ clockSeconds(time) }}</time>
      <span v-if="source" class="text-muted-foreground hidden w-32 shrink-0 truncate sm:block">{{ source }}</span>
      <span class="min-w-0 flex-1 truncate font-mono text-[11.5px]" :class="{ error: 'text-bad', warn: 'text-warn', info: '', debug: 'text-muted-foreground' }[lvl]">
        {{ entry.body.split('\n')[0] }}
        <template v-for="[k, v] in attrs.slice(0, 6)" :key="k">{{ ' ' }}<span class="text-muted-foreground">{{ k }}=</span><span class="text-foreground">{{ show(v) }}</span></template>
      </span>
      <ChevronRight class="text-muted-foreground mt-0.5 size-3.5 shrink-0 transition-transform" :class="open && 'rotate-90'" aria-hidden="true" />
    </button>
    <div v-if="open" class="flex flex-col gap-3 px-3 pt-1 pb-3 md:pr-5 md:pl-[33px]">
      <pre class="max-h-96 overflow-auto font-mono text-[11.5px] leading-[1.65] whitespace-pre-wrap [overflow-wrap:anywhere]">{{ entry.body }}</pre>
      <slot />
      <dl v-if="attrs.length" class="grid grid-cols-[minmax(0,auto)_minmax(0,1fr)] gap-x-4 font-mono text-[11.5px]">
        <template v-for="[k, v] in attrs" :key="k">
          <dt class="text-muted-foreground truncate py-0.5">{{ k }}</dt>
          <dd class="min-w-0 py-0.5 whitespace-pre-wrap [overflow-wrap:anywhere]"><button v-if="term(k, v)" type="button" class="hover:bg-accent -mx-1 rounded px-1 text-left" :title="`Show only ${term(k, v)}`" @click="$emit('filter', term(k, v))">{{ show(v) }}</button><template v-else>{{ show(v) }}</template></dd>
        </template>
      </dl>
      <p class="text-muted-foreground">{{ dateTime(time) }} · {{ appName(entry.app) }}{{ entry.service && entry.service !== entry.app ? `/${entry.service}` : '' }}</p>
    </div>
  </li>
</template>
