<script setup lang="ts">
import { clock, date } from '@/lib/format'
import { ranges, type Range } from '@/lib/range'

defineProps<{ name: Range | 'custom'; bounds: { from: number; to: number }; max?: Range }>()
defineEmits<{ pick: [Range] }>()

const names = Object.keys(ranges) as Range[]
const button = 'text-muted-foreground hover:text-foreground aria-pressed:bg-accent aria-pressed:text-foreground focus-visible:ring-ring/60 h-7 rounded-md px-2 tabular-nums outline-none focus-visible:ring-2'
</script>

<template>
  <div class="flex items-center gap-0.5" role="group" aria-label="Time range">
    <span v-if="name === 'custom'" class="bg-accent flex h-7 items-center rounded-md px-2 whitespace-nowrap tabular-nums">
      {{ date(bounds.from) }}, {{ clock(bounds.from) }} – {{ clock(bounds.to) }}
    </span>
    <button v-for="r in names.slice(0, max ? names.indexOf(max) + 1 : undefined)" :key="r" type="button" :aria-pressed="name === r" :class="button" @click="$emit('pick', r)">{{ r }}</button>
  </div>
</template>
