import assert from 'node:assert/strict'
import { mkdir, writeFile } from 'node:fs/promises'

const { chromium } = await import(process.env.PLAYWRIGHT_MODULE || 'playwright')
const browser = await chromium.launch({ headless: true, executablePath: process.env.CHROMIUM_PATH })
const page = await browser.newPage({ viewport: { width: 1360, height: 1000 } })
const base = process.env.HARNESS_URL || 'http://127.0.0.1:5199'
const passed = [], errors = []
const pass = value => { passed.push(value); console.log('PASS:', value) }
page.on('pageerror', error => errors.push(error.message))
const settings = async () => {
  await page.evaluate(() => { window.__app.getState().setSettingsTab('plugins'); window.__app.getState().setRailView('settings') })
  await page.getByRole('heading', { name: 'Plugins', exact: true }).waitFor()
  await page.getByRole('searchbox', { name: 'Find plugins' }).fill('Stash')
}
await mkdir('.artifacts/plugins', { recursive: true })
try {
  await page.goto(`${base}/harness/plugins.html`)
  await page.waitForFunction(() => window.__plugins.getSnapshot().plugins.every(p => p.status === 'ready'))
  await settings()
  const card = page.getByRole('region', { name: 'Stash plugin', exact: true })
  const enabled = card.getByRole('checkbox', { name: 'Enable Stash', exact: true })
  await card.getByText('Native services: running · 0 active tasks', { exact: true }).waitFor()
  await page.evaluate(() => localStorage.setItem('fixture.native.busy', 'devdeck.stash'))
  await enabled.uncheck()
  await card.getByText('Status: stopping', { exact: true }).waitFor()
  await card.getByText('Native services: stopping · 1 active tasks', { exact: true }).waitFor()
  assert.equal(await page.getByRole('navigation', { name: 'Primary navigation' }).getByRole('button', { name: 'Stash', exact: true }).count(), 0)
  await enabled.click()
  await page.getByRole('alert').filter({ hasText: 'still stopping' }).waitFor()
  assert(!await enabled.isChecked())
  await card.getByRole('button', { name: 'Retry stopping Stash', exact: true }).click()
  await card.getByText('Status: stopping', { exact: true }).waitFor()
  pass('Settings reports pending native work as stopping, blocks premature restart and supports retrying stop')
  await page.evaluate(async () => { localStorage.removeItem('fixture.native.busy'); await window.__plugins.refreshNative() })
  await card.getByText('Status: disabled', { exact: true }).waitFor()
  await card.getByText('Native services: stopped · 0 active tasks', { exact: true }).waitFor()
  pass('only native quiescence changes the interface from stopping to stopped')

  await page.evaluate(() => {
    const saved = JSON.parse(localStorage.getItem('devdeck.plugins.enabled.v1') ?? '{}')
    saved['devdeck.stash'] = true
    localStorage.setItem('devdeck.plugins.enabled.v1', JSON.stringify(saved))
  })
  await page.reload(); await settings()
  assert(!await enabled.isChecked())
  await card.getByText('Native services: stopped · 0 active tasks', { exact: true }).waitFor()
  pass('persisted native disablement wins over a stale browser preference after reload')
  await enabled.check()
  await card.getByText('Status: ready', { exact: true }).waitFor()
  await card.getByRole('checkbox', { name: 'Show Stash in menu' }).uncheck()
  assert(await enabled.isChecked())
  assert.equal(await page.evaluate(() => JSON.parse(localStorage.getItem('fixture.native.plugins'))['devdeck.stash']), true)
  await card.getByText('Native services: running · 0 active tasks', { exact: true }).waitFor()
  pass('menu visibility remains independent of native enablement')
  await page.screenshot({ path: '.artifacts/plugins/native-settings.png' })
  assert.deepEqual(errors, [])
} finally {
  await writeFile('.artifacts/plugins/native-browser-results.json', JSON.stringify({ passed, errors, boundary: 'Real Settings and registry with mocked native lifecycle replies; actual child cancellation is tested in Rust.' }, null, 2))
  await browser.close()
}
