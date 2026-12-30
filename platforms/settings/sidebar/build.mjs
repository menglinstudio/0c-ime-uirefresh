import { createHash } from 'node:crypto'
import { readFileSync } from 'node:fs'
import { build } from 'esbuild'

const options = {
  bundle: true,
  jsx: 'automatic',
  define: { 'process.env.NODE_ENV': '"production"' },
  minify: true,
  charset: 'utf8',
}

// GlassStyles 會插入一段固定的行內樣式。只允許該段樣式，升級時核對 CSP。
await build({
  ...options,
  stdin: {
    contents: "export { GLASS_CSS } from './src/components/liquid-glass/glass-layer'",
    resolveDir: process.cwd(),
  },
  platform: 'node',
  packages: 'external',
  format: 'esm',
  outfile: 'node_modules/glass-styles.mjs',
})
const { GLASS_CSS } = await import('./node_modules/glass-styles.mjs')
const hash = 'sha256-' + createHash('sha256').update(GLASS_CSS).digest('base64')
const { app } = JSON.parse(readFileSync('../tauri.conf.json', 'utf8'))
if (!app.security.csp.includes(hash)) throw new Error("請在 style-src 加入 '" + hash + "'")

await build({ ...options, entryPoints: ['src/search.tsx'], outfile: '../ui/sidebar-search.js' })
