import { Bell, ChartLine, Globe, LayoutList, ScrollText, Waypoints } from '@lucide/vue'

export const pages = [
  { to: '/', name: 'Overview', icon: LayoutList },
  { to: '/logs', name: 'Logs', icon: ScrollText },
  { to: '/traces', name: 'Traces', icon: Waypoints },
  { to: '/metrics', name: 'Metrics', icon: ChartLine },
  { to: '/traffic', name: 'Traffic', icon: Globe },
  { to: '/alerts', name: 'Alerts', icon: Bell },
]
