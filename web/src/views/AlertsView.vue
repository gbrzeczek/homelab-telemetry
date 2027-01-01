<script setup lang="ts">
import { computed, shallowRef, watch } from 'vue'
import AlertRow from '@/components/AlertRow.vue'
import PageHeader from '@/components/PageHeader.vue'
import { api } from '@/lib/api'
import { overview } from '@/lib/store'

const data = shallowRef<Awaited<ReturnType<typeof api.alerts>>>()
// A failure shows at the top of every page already.
watch(overview, () => api.alerts().then((d) => (data.value = d), () => {}), { immediate: true })
const now = computed(() => data.value?.alerts.filter((a) => !a.resolved) ?? [])
const past = computed(() => data.value?.alerts.filter((a) => a.resolved) ?? [])
</script>

<template>
  <PageHeader><h1 class="font-medium">Alerts</h1></PageHeader>
  <div v-if="data" class="flex-1 overflow-y-auto pb-8">
    <p class="px-3 py-5 text-lg font-semibold tracking-tight md:px-5">{{ now.length ? `${now.length} active` : 'Nothing needs attention' }}</p>
    <ul v-if="now.length" class="border-t"><AlertRow v-for="a in now" :key="a.id" :alert="a" /></ul>
    <template v-if="past.length">
      <h2 class="px-3 pt-6 pb-2 font-medium md:px-5">Resolved</h2>
      <ul class="border-t"><AlertRow v-for="a in past" :key="a.id" :alert="a" /></ul>
    </template>
    <section class="max-w-3xl px-3 pt-8 md:px-5">
      <h2 class="font-medium">What raises an alert</h2>
      <p class="text-muted-foreground mb-3">{{ data.notify ? 'Each one is also sent to your phone, and again when it ends.' : 'Notifications are off: NTFY_URL is not set.' }}</p>
      <dl class="grid gap-x-6 gap-y-1.5 sm:grid-cols-[8rem_1fr]">
        <template v-for="r in data.rules" :key="r.name"><dt>{{ r.name }}</dt><dd class="text-muted-foreground max-sm:mb-2">{{ r.text }}</dd></template>
      </dl>
    </section>
  </div>
</template>
