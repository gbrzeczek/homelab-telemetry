import { onMounted, onUnmounted } from 'vue'

/** Handles single keys on a page; not while typing or in a dialog, and never with a modifier. */
export function useKeys(handlers: Record<string, () => void>) {
  function onKey(e: KeyboardEvent) {
    if (e.defaultPrevented || e.metaKey || e.ctrlKey || e.altKey || e.repeat && !['j', 'k', 'ArrowDown', 'ArrowUp'].includes(e.key)) return
    const target = e.target as HTMLElement
    if (target.closest('input, textarea, select, [contenteditable], [role=dialog]') || document.querySelector('[role=dialog]')) return
    // Enter and arrows keep their meaning on a focused control.
    if (e.key === 'Enter' && target.closest('a, button')) return
    const handler = handlers[e.key]
    if (handler) {
      e.preventDefault()
      handler()
    }
  }
  onMounted(() => window.addEventListener('keydown', onKey))
  onUnmounted(() => window.removeEventListener('keydown', onKey))
}
