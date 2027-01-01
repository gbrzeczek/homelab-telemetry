<script setup lang="ts">
import { Keyboard, ScrollText, SunMoon } from '@lucide/vue'
import { useRouter } from 'vue-router'
import StateIcon from '@/components/StateIcon.vue'
import { CommandDialog, CommandEmpty, CommandGroup, CommandInput, CommandItem, CommandList, CommandShortcut } from '@/components/ui/command'
import { pages } from '@/lib/pages'
import { apps, others } from '@/lib/store'
import { toggleTheme } from '@/lib/theme'

const open = defineModel<boolean>('open', { required: true })
const emit = defineEmits<{ shortcuts: [] }>()
const router = useRouter()

function run(action: () => unknown) {
  open.value = false
  void action()
}
</script>

<template>
  <CommandDialog v-model:open="open" title="Search" description="Go to a page or an app">
    <CommandInput placeholder="Go to…" />
    <CommandList>
      <CommandEmpty>Nothing found.</CommandEmpty>
      <CommandGroup heading="Pages">
        <CommandItem v-for="(p, i) in pages" :key="p.to" :value="p.name" @select="run(() => router.push(p.to))">
          <component :is="p.icon" /> {{ p.name }} <CommandShortcut>{{ i + 1 }}</CommandShortcut>
        </CommandItem>
      </CommandGroup>
      <CommandGroup heading="Apps">
        <CommandItem v-for="a in [...apps, ...others]" :key="a.id" :value="a.name" @select="run(() => router.push({ name: 'app', params: { id: a.id } }))">
          <StateIcon :state="a.state" /> {{ a.name }}
        </CommandItem>
      </CommandGroup>
      <CommandGroup heading="Logs">
        <CommandItem v-for="a in [...apps, ...others]" :key="a.id" :value="`${a.name} logs`" @select="run(() => router.push({ name: 'logs', query: { app: a.id } }))">
          <ScrollText /> {{ a.name }} logs
        </CommandItem>
      </CommandGroup>
      <CommandGroup heading="Other">
        <CommandItem value="theme" @select="run(toggleTheme)"><SunMoon /> Switch theme</CommandItem>
        <CommandItem value="shortcuts" @select="run(() => emit('shortcuts'))"><Keyboard /> Keyboard shortcuts <CommandShortcut>?</CommandShortcut></CommandItem>
      </CommandGroup>
    </CommandList>
  </CommandDialog>
</template>
