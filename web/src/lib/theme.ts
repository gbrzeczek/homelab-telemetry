import { ref } from 'vue'

export const dark = ref(document.documentElement.classList.contains('dark'))

function apply(value: boolean) {
  dark.value = value
  document.documentElement.classList.toggle('dark', value)
}

export function toggleTheme() {
  apply(!dark.value)
  try {
    localStorage.setItem('theme', dark.value ? 'dark' : 'light')
  } catch {
    // Private windows can refuse; the choice then lasts until a reload.
  }
}

// Follow the system until the user picks one.
matchMedia('(prefers-color-scheme: dark)').addEventListener('change', (e) => {
  try {
    if (localStorage.getItem('theme')) return
  } catch {
    // Nothing was stored.
  }
  apply(e.matches)
})
