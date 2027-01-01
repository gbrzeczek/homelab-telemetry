import { createRouter, createWebHistory } from 'vue-router'
import AlertsView from './views/AlertsView.vue'
import AppView from './views/AppView.vue'
import LogsView from './views/LogsView.vue'
import MetricsView from './views/MetricsView.vue'
import OverviewView from './views/OverviewView.vue'
import TrafficView from './views/TrafficView.vue'
import TracesView from './views/TracesView.vue'
import TraceView from './views/TraceView.vue'

export const router = createRouter({
  history: createWebHistory(),
  routes: [
    { path: '/', name: 'overview', component: OverviewView, meta: { title: 'Homelab' } },
    { path: '/apps/:id', name: 'app', component: AppView, props: true },
    { path: '/logs', name: 'logs', component: LogsView, meta: { title: 'Logs' } },
    { path: '/traces', name: 'traces', component: TracesView, meta: { title: 'Traces' } },
    { path: '/traces/:trace', name: 'trace', component: TraceView, props: true, meta: { title: 'Trace' } },
    { path: '/metrics', name: 'metrics', component: MetricsView, meta: { title: 'Metrics' } },
    { path: '/traffic', name: 'traffic', component: TrafficView, meta: { title: 'Traffic' } },
    { path: '/alerts', name: 'alerts', component: AlertsView, meta: { title: 'Alerts' } },
    { path: '/:rest(.*)*', redirect: '/' },
  ],
})

router.afterEach((to) => {
  document.title = String(to.meta.title ?? to.params.id ?? 'Homelab')
})
