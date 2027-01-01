<script setup lang="ts">
import { Kbd } from '@/components/ui/kbd'
import { Tooltip, TooltipContent, TooltipTrigger } from '@/components/ui/tooltip'

defineProps<{ text: string; keys?: string }>()
</script>

<template>
  <Tooltip>
    <TooltipTrigger as-child><slot /></TooltipTrigger>
    <TooltipContent>
      {{ text }} <Kbd v-if="keys" class="ml-1">{{ keys }}</Kbd>
    </TooltipContent>
  </Tooltip>
</template>
