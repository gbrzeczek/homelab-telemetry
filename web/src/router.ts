import { createRouter, createWebHistory } from 'vue-router'
import AlertsView from './views/AlertsView.vue'
import AppView from './views/AppView.vue'
import LogsView from './views/LogsView.vue'
import OverviewView from './views/OverviewView.vue'

export const router = createRouter({
  history: createWebHistory(),
  routes: [
    { path: '/', name: 'overview', component: OverviewView, meta: { title: 'Homelab' } },
    { path: '/apps/:id', name: 'app', component: AppView, props: true },
    { path: '/logs', name: 'logs', component: LogsView, meta: { title: 'Logs' } },
    { path: '/alerts', name: 'alerts', component: AlertsView, meta: { title: 'Alerts' } },
    { path: '/:rest(.*)*', redirect: '/' },
  ],
})

router.afterEach((to) => {
  document.title = String(to.meta.title ?? to.params.id ?? 'Homelab')
})
