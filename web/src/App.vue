<script setup lang="ts">
import { useEventListener, useMediaQuery } from '@vueuse/core'
import { CloudOff } from '@lucide/vue'
import { onMounted, provide, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import AppSidebar from '@/components/AppSidebar.vue'
import CommandMenu from '@/components/CommandMenu.vue'
import ShortcutsDialog from '@/components/ShortcutsDialog.vue'
import { Sheet, SheetContent, SheetDescription, SheetTitle } from '@/components/ui/sheet'
import { TooltipProvider } from '@/components/ui/tooltip'
import { useKeys } from '@/lib/keys'
import { pages } from '@/lib/pages'
import { duration } from '@/lib/format'
import { error, now, overview, startPolling } from '@/lib/store'

const menu = ref(false)
const search = ref(false)
const shortcuts = ref(false)
const wide = useMediaQuery('(min-width: 768px)')
const route = useRoute()
const router = useRouter()

provide('openMenu', () => (menu.value = true))
watch(() => route.fullPath, () => (menu.value = false))
onMounted(startPolling)
useKeys({
  '?': () => (shortcuts.value = true),
  ...Object.fromEntries(pages.map((p, i) => [String(i + 1), () => router.push(p.to)])),
})
useEventListener('keydown', (e) => {
  if ((e.metaKey || e.ctrlKey) && e.key === 'k') {
    e.preventDefault()
    search.value = !search.value
  }
})
</script>

<template>
  <TooltipProvider :delay-duration="300">
    <div class="flex h-dvh">
      <aside v-if="wide" class="bg-sidebar w-56 shrink-0 border-r">
        <AppSidebar @search="search = true" />
      </aside>
      <Sheet v-else v-model:open="menu">
        <SheetContent side="left" class="bg-sidebar w-64 p-0">
          <SheetTitle class="sr-only">Menu</SheetTitle>
          <SheetDescription class="sr-only">Pages and apps</SheetDescription>
          <AppSidebar @search="((menu = false), (search = true))" />
        </SheetContent>
      </Sheet>
      <main class="flex min-w-0 flex-1 flex-col">
        <div v-if="error || (overview && overview.now - overview.last_report > 180)" role="alert" class="border-bad-mark/30 bg-bad-mark/8 flex items-center gap-2 border-b px-4 py-2">
          <CloudOff class="text-bad-mark size-4 shrink-0" />
          <template v-if="error">{{ error }} Trying again…</template>
          <template v-else-if="overview?.last_report">No telemetry for {{ duration(now - overview.last_report) }}. What you see is old.</template>
          <template v-else>No telemetry yet. Is the Collector running?</template>
        </div>
        <RouterView />
      </main>
    </div>
    <CommandMenu v-model:open="search" @shortcuts="shortcuts = true" />
    <ShortcutsDialog v-model:open="shortcuts" />
  </TooltipProvider>
</template>
