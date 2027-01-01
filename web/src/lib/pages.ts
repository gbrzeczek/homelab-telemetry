import { Bell, LayoutList, ScrollText } from '@lucide/vue'

export const pages = [
  { to: '/', name: 'Overview', icon: LayoutList },
  { to: '/logs', name: 'Logs', icon: ScrollText },
  { to: '/alerts', name: 'Alerts', icon: Bell },
]
