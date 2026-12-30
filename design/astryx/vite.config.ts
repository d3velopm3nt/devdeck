import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'
import { fileURLToPath } from 'node:url'
import { resolve } from 'node:path'
const root = fileURLToPath(new URL('.', import.meta.url))
export default defineConfig({
  root,
  plugins: [react()],
  base: './',
  server: {
    host: '127.0.0.1',
    port: 5188,
    strictPort: true,
    fs: { allow: [resolve(root, '../..')] },
  },
  build: { outDir: 'dist', emptyOutDir: true },
})
