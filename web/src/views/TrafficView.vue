<script setup lang="ts">
import { ShieldAlert } from '@lucide/vue'
import { computed, onUnmounted, ref, shallowRef, watch } from 'vue'
import { useRoute } from 'vue-router'
import PageHeader from '@/components/PageHeader.vue'
import RangePicker from '@/components/RangePicker.vue'
import { api, type Traffic } from '@/lib/api'
import { ago, count, percent, plural } from '@/lib/format'
import { ranges, useRange } from '@/lib/range'
import { appName, message, now } from '@/lib/store'

const route = useRoute()
const { name, bounds, pick } = useRange()
const data = shallowRef<Traffic>()
const error = ref('')
let running: AbortController | undefined

watch(
  [name, () => route.query.from, () => route.query.to],
  async () => {
    running?.abort()
    const mine = (running = new AbortController())
    const range = name.value === 'custom' ? bounds.value : { from: Math.floor(Date.now() / 1000) - ranges[name.value] }
    try {
      data.value = await api.traffic(range, mine.signal)
      error.value = ''
    } catch (e) {
      if (!mine.signal.aborted) error.value = message(e)
    }
  },
  { immediate: true },
)
onUnmounted(() => running?.abort())

const suspicious = computed(() => data.value?.traffic.clients.filter((c) => c.flags.length) ?? [])
const reaches = { all: 'Every network', lan: 'Local network', tailnet: 'Tailnet', local: 'This server only' }
const expected = (p: NonNullable<Traffic['ports']>[number]) => p.reach === 'tailnet' || p.reach === 'local' || data.value!.expected_ports.includes(p.port)
const exposed = computed(() => data.value?.ports?.filter((p) => p.reach !== 'local') ?? [])
const head = 'text-muted-foreground bg-sidebar border-y text-[11.5px]'
const row = '*:px-3 md:*:first:pl-5 md:*:last:pr-5'
</script>

<template>
  <PageHeader>
    <h1 class="font-medium">Traffic</h1>
    <RangePicker class="ml-auto" :name="name" :bounds="bounds" max="7d" @pick="pick" />
  </PageHeader>
  <div class="flex-1 overflow-y-auto pb-8">
    <p v-if="error" class="text-bad px-3 py-3 md:px-5">{{ error }}</p>
    <template v-if="data">
      <p class="px-3 pt-5 text-lg font-semibold tracking-tight md:px-5">{{ plural(data.traffic.requests, 'request') }}</p>
      <p v-if="!data.traffic.requests" class="text-muted-foreground px-3 md:px-5">Requests show up here when an app, or the proxy in front of it, sends traces.</p>

      <section v-if="suspicious.length" class="px-3 pt-5 md:px-5">
        <h2 class="mb-1.5 flex items-center gap-2 font-medium"><ShieldAlert class="text-warn-mark size-4" aria-hidden="true" /> Suspicious</h2>
        <ul class="flex flex-col gap-1">
          <li v-for="c in suspicious" :key="c.address">
            <span class="font-mono text-[11.5px]">{{ c.address }}</span> <span class="text-muted-foreground">({{ c.private ? 'a device of yours' : 'internet' }}, {{ ago(c.last, now) }})</span> {{ c.flags.join('; ') }}
          </li>
        </ul>
      </section>

      <div class="grid gap-x-8 xl:grid-cols-2">
        <section v-if="data.traffic.sites.length" class="overflow-x-auto pt-6">
          <h2 class="px-3 pb-2 font-medium md:px-5">Sites</h2>
          <table class="w-full text-right whitespace-nowrap tabular-nums">
            <thead :class="head"><tr :class="row" class="h-8 *:font-normal"><th class="text-left">App</th><th>Requests</th><th>Refused (4xx)</th><th>Failed (5xx)</th></tr></thead>
            <tbody>
              <tr v-for="s in data.traffic.sites" :key="s.app" :class="row" class="h-9 border-b">
                <td class="text-left"><RouterLink :to="{ name: 'app', params: { id: s.app } }" class="hover:underline">{{ appName(s.app) }}</RouterLink></td>
                <td>{{ count(s.requests) }}</td><td class="text-muted-foreground">{{ count(s.refused) }}</td>
                <td :class="s.failed ? 'text-bad' : 'text-muted-foreground'">{{ s.failed ? `${count(s.failed)} (${percent((s.failed / s.requests) * 100)})` : 0 }}</td>
              </tr>
            </tbody>
          </table>
        </section>

        <section v-if="data.traffic.failing.length" class="min-w-0 pt-6">
          <h2 class="px-3 pb-2 font-medium md:px-5">Failing paths</h2>
          <ul class="border-t">
            <li v-for="f in data.traffic.failing.slice(0, 12)" :key="f.app + f.path + f.status" :class="row" class="flex h-9 items-center border-b tabular-nums">
              <span class="w-16 shrink-0" :class="f.status >= 500 ? 'text-bad' : 'text-muted-foreground'">{{ f.status }}</span>
              <span class="min-w-0 flex-1 truncate font-mono text-[11.5px]" :title="f.path">{{ f.path }} <span v-if="f.probe" class="text-muted-foreground font-sans">probe</span></span>
              <span class="text-muted-foreground hidden shrink-0 sm:block">{{ appName(f.app) }}</span>
              <span class="w-16 shrink-0 text-right">{{ count(f.count) }}×</span>
            </li>
          </ul>
        </section>

        <section v-if="data.traffic.clients.length" class="overflow-x-auto pt-6">
          <h2 class="px-3 pb-2 font-medium md:px-5">Clients</h2>
          <table class="w-full text-right whitespace-nowrap tabular-nums">
            <thead :class="head"><tr :class="row" class="h-8 *:font-normal"><th class="text-left">Address</th><th class="text-left">Program</th><th>Requests</th><th>Refused</th><th>Last</th></tr></thead>
            <tbody>
              <tr v-for="c in data.traffic.clients.slice(0, 20)" :key="c.address" :class="row" class="h-9 border-b">
                <td class="text-left font-mono text-[11.5px]">{{ c.address }}</td>
                <td class="text-muted-foreground max-w-48 truncate text-left" :title="c.agent">{{ c.agent }}</td>
                <td>{{ count(c.requests) }}</td><td class="text-muted-foreground">{{ count(c.refused) }}</td><td class="text-muted-foreground">{{ ago(c.last, now) }}</td>
              </tr>
            </tbody>
          </table>
        </section>

        <section v-if="exposed.length" class="pt-6">
          <h2 class="px-3 pb-2 font-medium md:px-5">Open ports</h2>
          <ul class="border-t">
            <li v-for="p in exposed" :key="p.address + p.port" :class="row" class="flex h-9 items-center border-b tabular-nums">
              <span class="w-20 shrink-0 font-medium">{{ p.port }}</span>
              <span class="text-muted-foreground min-w-0 flex-1 truncate font-mono text-[11.5px]">{{ p.address }}</span>
              <span :class="expected(p) ? 'text-muted-foreground' : 'text-warn'">{{ reaches[p.reach] }}{{ expected(p) ? '' : ', not expected' }}</span>
            </li>
          </ul>
        </section>
      </div>
    </template>
  </div>
</template>
