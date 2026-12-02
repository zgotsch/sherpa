import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

const stageshowRoot = resolve(fileURLToPath(new URL('.', import.meta.url)), '..')

export default defineConfig({
  plugins: [react()],
  build: { target: 'es2022' },
  server: { host: '127.0.0.1', fs: { allow: ['..', '../..'] } },
  resolve: {
    dedupe: ['react', 'react-dom'],
    alias: {
      // design/scene lives outside stageshow/; pin deps to this package.
      'lucide-react': resolve(stageshowRoot, 'node_modules/lucide-react'),
      react: resolve(stageshowRoot, 'node_modules/react'),
      'react-dom': resolve(stageshowRoot, 'node_modules/react-dom'),
    },
  },
})
