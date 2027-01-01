<script setup lang="ts">
import { Menu } from '@lucide/vue'
import { inject } from 'vue'
import { Button } from '@/components/ui/button'

const openMenu = inject<() => void>('openMenu')
</script>

<template>
  <header class="flex h-12 shrink-0 items-center gap-2 border-b px-3 md:px-5">
    <Button variant="ghost" size="icon-sm" class="md:hidden" aria-label="Menu" @click="openMenu"><Menu /></Button>
    <slot />
  </header>
</template>
