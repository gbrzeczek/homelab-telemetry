<script setup lang="ts">
import { Moon, Search, Sun } from '@lucide/vue'
import StateIcon from '@/components/StateIcon.vue'
import { Button } from '@/components/ui/button'
import { Kbd } from '@/components/ui/kbd'
import { pages } from '@/lib/pages'
import { active, apps, others } from '@/lib/store'
import { dark, toggleTheme } from '@/lib/theme'

const emit = defineEmits<{ search: [] }>()

const item = 'flex h-7 items-center gap-2 rounded-md px-2 text-muted-foreground hover:bg-accent hover:text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring/60'
</script>

<template>
  <div class="flex h-full flex-col gap-4 p-2.5">
    <div class="flex h-8 items-center gap-2 px-2">
      <img src="/favicon.svg" alt="" class="size-5" />
      <span class="font-semibold">Homelab</span>
      <Button variant="ghost" size="icon-sm" class="-mr-2 ml-auto" :aria-label="dark ? 'Use the light theme' : 'Use the dark theme'" @click="toggleTheme">
        <Sun v-if="dark" /><Moon v-else />
      </Button>
    </div>

    <nav class="flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto">
      <div class="flex flex-col gap-px">
        <button type="button" :class="item" @click="emit('search')">
          <Search class="size-4" /> Search <Kbd class="ml-auto">⌘K</Kbd>
        </button>
        <RouterLink v-for="p in pages" :key="p.to" :to="p.to" :class="[item, $route.path === p.to || (p.to !== '/' && $route.path.startsWith(`${p.to}/`)) ? 'bg-accent text-foreground!' : '']">
          <component :is="p.icon" class="size-4" /> {{ p.name }}
          <span v-if="p.to === '/alerts' && active.length" class="bg-bad-mark/12 text-bad ml-auto rounded px-1.5 text-[11px] font-medium tabular-nums">{{ active.length }}</span>
        </RouterLink>
      </div>

      <div v-for="group in [{ name: 'Apps', apps }, { name: 'Other containers', apps: others }]" v-show="group.apps.length" :key="group.name">
        <h2 class="text-muted-foreground px-2 pb-1 text-[11px] font-medium">{{ group.name }}</h2>
        <div class="flex flex-col gap-px">
          <RouterLink v-for="a in group.apps" :key="a.id" :to="{ name: 'app', params: { id: a.id } }" :class="item" active-class="bg-accent text-foreground!">
            <StateIcon :state="a.state" class="size-3.5" /> <span class="truncate">{{ a.name }}</span>
          </RouterLink>
        </div>
      </div>
    </nav>
  </div>
</template>
