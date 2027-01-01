<script setup lang="ts">
import { AlertTriangle, CircleCheck, CircleDashed, CircleX } from '@lucide/vue'
import type { AppState } from '@/lib/api'

defineProps<{ state: AppState }>()

const icons = {
  ok: { icon: CircleCheck, label: 'Running', class: 'text-ok-mark' },
  warning: { icon: AlertTriangle, label: 'Needs attention', class: 'text-warn-mark' },
  down: { icon: CircleX, label: 'Down', class: 'text-bad-mark' },
  unknown: { icon: CircleDashed, label: 'No data', class: 'text-muted-foreground' },
}
</script>

<template>
  <component :is="icons[state].icon" class="size-4 shrink-0" :class="icons[state].class" role="img" :aria-label="icons[state].label" />
</template>
