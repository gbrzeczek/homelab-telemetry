<script setup lang="ts">
import { AlertTriangle, CircleCheck, CircleX } from '@lucide/vue'
import type { Alert } from '@/lib/api'
import { ago, dateTime, duration, when } from '@/lib/format'
import { now } from '@/lib/store'

defineProps<{ alert: Alert }>()
</script>

<template>
  <li class="hover:bg-accent/60 relative flex items-start gap-3 border-b px-3 py-2 md:px-5">
    <CircleCheck v-if="alert.resolved" class="text-muted-foreground mt-0.5 size-4 shrink-0" role="img" aria-label="Resolved" />
    <CircleX v-else-if="alert.severity === 'critical'" class="text-bad-mark mt-0.5 size-4 shrink-0" role="img" aria-label="Critical" />
    <AlertTriangle v-else class="text-warn-mark mt-0.5 size-4 shrink-0" role="img" aria-label="Warning" />
    <p class="min-w-0 flex-1">
      <RouterLink :to="alert.app === 'host' ? '/' : { name: 'app', params: { id: alert.app } }" class="font-medium outline-none after:absolute after:inset-0">{{ alert.title }}</RouterLink>
      {{ ' ' }}<span class="text-muted-foreground">{{ alert.detail }}</span>
    </p>
    <time class="text-muted-foreground shrink-0 tabular-nums" :title="dateTime(alert.started)">
      {{ alert.resolved ? `${when(alert.started, now)}, for ${duration(alert.resolved - alert.started)}` : ago(alert.started, now) }}
    </time>
  </li>
</template>
