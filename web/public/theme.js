// Keep in step with src/lib/theme.ts.
;(() => {
  let theme = null
  try {
    theme = localStorage.getItem('theme')
  } catch {}
  const dark = theme ? theme === 'dark' : matchMedia('(prefers-color-scheme: dark)').matches
  document.documentElement.classList.toggle('dark', dark)
})()
