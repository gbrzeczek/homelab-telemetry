import { computed, ref, shallowRef } from 'vue'
import { api, type App, type AppState, type Overview } from './api'

/** The overview, shared by the sidebar, the command menu and the pages. */
export const overview = shallowRef<Overview>()
export const error = ref('')
/** Seconds since 1970. Ticks, so that "3m ago" stays true. */
export const now = ref(Date.now() / 1000)

const order: AppState[] = ['down', 'warning', 'ok', 'unknown']
const sorted = (list: App[]) => list.sort((a, b) => order.indexOf(a.state) - order.indexOf(b.state) || a.name.localeCompare(b.name))

export const apps = computed(() => sorted((overview.value?.apps ?? []).filter((a) => a.configured)))
/** Found by their telemetry, not in the config. */
export const others = computed(() => sorted((overview.value?.apps ?? []).filter((a) => !a.configured)))
export const active = computed(() => (overview.value?.alerts ?? []).filter((a) => !a.resolved))
export const appName = (id: string) => overview.value?.apps.find((a) => a.id === id)?.name ?? (id === 'host' ? 'server' : id)

let timer: ReturnType<typeof setTimeout> | undefined

async function refresh() {
  clearTimeout(timer)
  try {
    overview.value = await api.overview()
    error.value = ''
  } catch (e) {
    error.value = message(e)
  }
  now.value = Date.now() / 1000
  if (!document.hidden) timer = setTimeout(refresh, 15_000)
}

export function startPolling() {
  void refresh()
  document.addEventListener('visibilitychange', () => (document.hidden ? clearTimeout(timer) : void refresh()))
}

export const message = (e: unknown) => (e instanceof Error ? e.message : String(e))
