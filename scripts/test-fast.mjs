// Daily test tier: skips the integration files listed in test/slow-tests.json.
// `pnpm test` still runs everything; run it before packaging.
import { spawnSync } from 'node:child_process'
import { readFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import path from 'node:path'

const slow = JSON.parse(readFileSync(new URL('../test/slow-tests.json', import.meta.url), 'utf8'))
const vitest = path.join(path.dirname(createRequire(import.meta.url).resolve('vitest/package.json')), 'vitest.mjs')
const args = [vitest, 'run', ...slow.flatMap(file => ['--exclude', file]), ...process.argv.slice(2)]
const result = spawnSync(process.execPath, args, { stdio: 'inherit' })
process.exit(result.status ?? 1)
