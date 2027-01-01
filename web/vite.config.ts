import { writeFileSync } from 'node:fs'
import { fileURLToPath, URL } from 'node:url'
import tailwindcss from '@tailwindcss/vite'
import vue from '@vitejs/plugin-vue'
import { defineConfig } from 'vite'

export default defineConfig({
  plugins: [
    vue(),
    tailwindcss(),
    {
      // The Rust build embeds dist/, so it must exist even before the first build here.
      name: 'keep-gitkeep',
      closeBundle() {
        writeFileSync(fileURLToPath(new URL('./dist/.gitkeep', import.meta.url)), '')
      },
    },
  ],
  resolve: { alias: { '@': fileURLToPath(new URL('./src', import.meta.url)) } },
  // `cargo run -- demo` serves the API on :8080.
  server: { proxy: { '/api': process.env.API ?? 'http://127.0.0.1:8080' } },
  // No data: URIs (the CSP allows only same-origin fonts and scripts).
  build: { outDir: 'dist', emptyOutDir: true, assetsInlineLimit: 0 },
})
