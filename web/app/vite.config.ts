import { defineConfig } from 'vite'
import preact from '@preact/preset-vite'

const apiTarget = process.env.DALI2RUST_API_TARGET ?? 'http://127.0.0.1:8080'

function ownPage(origin: string | undefined, host: string | undefined): boolean {
  if (!origin || !host) return false
  try {
    return new URL(origin).host.toLowerCase() === host.toLowerCase()
  } catch {
    return false
  }
}

export default defineConfig({
  plugins: [preact()],
  server: {
    proxy: {
      '/api': {
        target: apiTarget,
        changeOrigin: true,
        ws: true,
        rewriteWsOrigin: true,
        configure: (proxy) =>
          proxy.on('proxyReq', (request, incoming) => {
            if (ownPage(incoming.headers.origin, incoming.headers.host)) request.removeHeader('origin')
          }),
      },
    },
  },
  build: {
    rollupOptions: {
      output: {
        entryFileNames: 'assets/app.js',
        chunkFileNames: 'assets/[name].js',
        assetFileNames: 'assets/app[extname]',
      },
    },
  },
})
