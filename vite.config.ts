import { defineConfig } from 'vite'
import { configDefaults } from 'vitest/config'
import react from '@vitejs/plugin-react'
import tailwindcss from '@tailwindcss/vite'
import { readFileSync } from 'node:fs'

const pkg = JSON.parse(readFileSync(new URL('./package.json', import.meta.url), 'utf-8')) as { version: string }

const PRODUCTION_HTML_CSP = [
  "default-src 'self' tauri: asset:",
  "script-src 'self'",
  "style-src 'self' 'unsafe-inline'",
  "img-src 'self' data: blob: asset: tauri:",
  "font-src 'self' data:",
  "connect-src 'self' ipc: http://ipc.localhost https://ipc.localhost tauri:",
  "object-src 'none'",
  "base-uri 'self'",
  "form-action 'self'",
].join('; ')

export default defineConfig({
  base: './',
  plugins: [
    {
      name: 'leekwriter-production-csp',
      apply: 'build',
      transformIndexHtml(html) {
        return html.replace(
          '<meta charset="UTF-8" />',
          `<meta charset="UTF-8" />\n    <meta http-equiv="Content-Security-Policy" content="${PRODUCTION_HTML_CSP}" />`,
        )
      },
    },
    tailwindcss(),
    react(),
  ],
  publicDir: 'public',
  server: {
    host: '127.0.0.1',
    port: 5181,
    strictPort: true,
    watch: {
      ignored: ['**/docs/**', '**/src-tauri/**'],
    },
  },
  define: {
    __APP_VERSION__: JSON.stringify(pkg.version),
  },
  optimizeDeps: {
    entries: ['index.html', 'src/**/*.{ts,tsx}'],
  },
  test: {
    setupFiles: ['test/setup-tmpdir.ts', 'test/setup-locale.ts', 'test/setup-buffer-equality.ts'],
    testTimeout: 60_000,
    hookTimeout: 60_000,
    exclude: [
      ...configDefaults.exclude,
      '**/.worktrees/**',
      '**/.pnpm-store/**',
      '**/.workbuddy/**',
      '**/.runtime/**',
      '**/src-tauri/**',
    ],
  },
  build: {
    outDir: 'dist-tauri',
    emptyOutDir: true,
    rollupOptions: {
      onwarn(warning, defaultHandler) {
        if (warning.code === 'INEFFECTIVE_DYNAMIC_IMPORT') return
        if (warning.message?.includes('Invalid key')) return
        defaultHandler(warning)
      },
    },
  },
})
