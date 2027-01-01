<script setup lang="ts">
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Kbd, KbdGroup } from '@/components/ui/kbd'

const open = defineModel<boolean>('open', { required: true })
const keys: [string, string[]][] = [
  ['Search', ['⌘', 'K']],
  ['Pages, in the order of the menu', ['1', '…']],
  ['Search the logs', ['/']],
  ['Read a chart', ['←', '→']],
  ['This list', ['?']],
]
</script>

<template>
  <Dialog v-model:open="open">
    <DialogContent class="sm:max-w-sm">
      <DialogHeader>
        <DialogTitle class="text-sm">Keyboard shortcuts</DialogTitle>
        <DialogDescription class="sr-only">Keys that work on every page</DialogDescription>
      </DialogHeader>
      <dl class="flex flex-col gap-2.5">
        <div v-for="[name, list] in keys" :key="name" class="flex items-center justify-between">
          <dt class="text-muted-foreground">{{ name }}</dt>
          <dd><KbdGroup><Kbd v-for="k in list" :key="k">{{ k }}</Kbd></KbdGroup></dd>
        </div>
      </dl>
    </DialogContent>
  </Dialog>
</template>
