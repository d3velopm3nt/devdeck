// Bundle TypeScript tests with the existing toolchain, including on Node 20.
import { build } from 'esbuild'
import { mkdir } from 'node:fs/promises'
import { spawnSync } from 'node:child_process'

await mkdir('.artifacts/plugins', { recursive: true })
await build({ entryPoints: ['harness/plugins.test.mjs'], outfile: '.artifacts/plugins/registry.test.mjs', bundle: true, platform: 'node', format: 'esm' })
const result = spawnSync(process.execPath, ['--test', '.artifacts/plugins/registry.test.mjs'], { stdio: 'inherit' })
if (result.error) throw result.error
process.exitCode = result.status ?? 1
