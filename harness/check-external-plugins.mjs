import assert from 'node:assert/strict'
import { mkdir, writeFile } from 'node:fs/promises'

const { chromium } = await import(process.env.PLAYWRIGHT_MODULE || 'playwright')
const browser = await chromium.launch({ headless: true, executablePath: process.env.CHROMIUM_PATH })
const context = await browser.newContext({ viewport: { width: 1360, height: 1100 } })
const page = await context.newPage()
const base = process.env.HARNESS_URL || 'http://127.0.0.1:5199'
const passed = [], errors = []
page.on('pageerror', error => { if (!error.message.includes('Fixture background crash')) errors.push(error.message) })
const pass = message => { passed.push(message); console.log('PASS:', message) }
const settings = async () => {
  await page.evaluate(() => { window.__app.getState().setSettingsTab('plugins'); window.__app.getState().setRailView('settings') })
  await page.getByRole('heading', { name: 'Plugins', exact: true }).waitFor()
  await page.getByRole('searchbox', { name: 'Find plugins' }).fill('Focus Notes')
}
const review = async () => {
  await page.getByRole('textbox', { name: 'Plugin package folder' }).fill('fixture/focus-notes')
  await page.getByRole('button', { name: 'Review package', exact: true }).click()
  await page.getByRole('region', { name: 'Plugin package review' }).waitFor()
}
const install = async () => {
  await review()
  await page.getByRole('button', { name: 'Install reviewed package' }).click()
  await page.getByText(/installed\. Enable it below when ready\./).waitFor()
}
const card = page.getByRole('region', { name: 'Focus Notes plugin', exact: true })
const enabled = card.getByRole('checkbox', { name: 'Enable Focus Notes', exact: true })
const heartbeat = () => page.evaluate(() => JSON.parse(localStorage.getItem('devdeck.plugins.external-preferences.example.focus-notes') ?? '{}').heartbeat)
await mkdir('.artifacts/plugins', { recursive: true })
try {
  await page.goto(`${base}/harness/plugins.html`)
  await page.waitForFunction(() => window.__plugins.getSnapshot().plugins.filter(p => p.manifest.runtime === 'bundled').every(p => p.status === 'ready'))
  await settings()
  await page.evaluate(() => localStorage.setItem('fixture.external.heartbeat', 'yes'))
  await install()
  assert(!await enabled.isChecked())
  await card.getByText('Status: disabled', { exact: true }).waitFor()
  assert.equal(await page.locator('iframe[title="Focus Notes background"]').count(), 0)
  pass('Settings reviews and installs an external package without executing it; it starts disabled')

  await enabled.check()
  await card.getByText('Status: ready', { exact: true }).waitFor()
  await page.waitForFunction(() => Number(JSON.parse(localStorage.getItem('devdeck.plugins.external-preferences.example.focus-notes') ?? '{}').heartbeat) > 0)
  const settingFrame = page.frameLocator('iframe[title="Focus Notes preferences"]')
  await settingFrame.getByRole('textbox', { name: 'Greeting on your notes page' }).fill('One step at a time')
  await settingFrame.getByRole('button', { name: 'Save greeting' }).click()
  await settingFrame.getByText('Greeting saved.').waitFor()
  await card.getByRole('button', { name: 'Open Focus Notes', exact: true }).click()
  const frame = page.frameLocator('iframe[title="Focus Notes"]')
  await frame.getByRole('heading', { name: 'Focus Notes', exact: true }).waitFor()
  await frame.getByText('One step at a time', { exact: true }).waitFor()
  await frame.getByRole('textbox', { name: 'Your note' }).fill('Preserve this across replacement and reinstall')
  await frame.getByRole('button', { name: 'Save note' }).click()
  await frame.getByText('Note saved.').waitFor()
  pass('An installed dedicated worker handles a registered command; real isolated pages and settings use scoped preferences')

  const contentFrame = await page.locator('iframe[title="Focus Notes"]').elementHandle().then(handle => handle.contentFrame())
  const isolation = await contentFrame.evaluate(async () => {
    let parentBlocked = false, capabilityBlocked = false, foreignPageBlocked = false, networkBlocked = false
    try { void parent.document.body } catch { parentBlocked = true }
    try { await devdeck.usage.read(7) } catch { capabilityBlocked = true }
    try { await devdeck.openPage('devdeck.analytics/overview') } catch { foreignPageBlocked = true }
    try { await fetch('https://example.com') } catch { networkBlocked = true }
    return { parentBlocked, capabilityBlocked, foreignPageBlocked, networkBlocked, nativeUnavailable: typeof window.__TAURI_INTERNALS__ === 'undefined' }
  })
  assert.deepEqual(isolation, { parentBlocked: true, capabilityBlocked: true, foreignPageBlocked: true, networkBlocked: true, nativeUnavailable: true })
  assert.equal(await page.locator('iframe[title="Focus Notes"]').getAttribute('sandbox'), 'allow-scripts')
  pass('External UI cannot access host DOM or native IPC; undeclared usage, foreign navigation and network fetches are rejected')

  await settings()
  await card.getByRole('combobox', { name: 'Menu section for Focus Notes' }).selectOption('primary')
  await card.getByRole('checkbox', { name: 'Show Focus Notes in menu' }).uncheck()
  const before = Number(await heartbeat())
  await page.waitForFunction(value => Number(JSON.parse(localStorage.getItem('devdeck.plugins.external-preferences.example.focus-notes') ?? '{}').heartbeat) > value, before)
  const secondWindow = await page.context().newPage()
  await secondWindow.goto(`${base}/harness/plugins.html`)
  await secondWindow.waitForFunction(() => window.__plugins.getSnapshot().plugins.some(p => p.manifest.id === 'example.focus-notes' && p.status === 'ready'))
  await enabled.uncheck()
  await card.getByText('Status: disabled', { exact: true }).waitFor()
  await secondWindow.waitForFunction(() => window.__plugins.getSnapshot().plugins.some(p => p.manifest.id === 'example.focus-notes' && !p.enabled))
  assert.equal(await secondWindow.locator('iframe[title="Focus Notes background"]').count(), 0)
  await secondWindow.close()
  assert.equal(await page.locator('iframe[title="Focus Notes background"]').count(), 0)
  const stopped = await heartbeat()
  await page.waitForTimeout(800)
  assert.equal(await heartbeat(), stopped)
  pass('Hiding a menu entry keeps the external worker running; disabling terminates frames and workers across open windows')

  await page.reload(); await settings()
  assert(!await enabled.isChecked())
  await page.evaluate(() => localStorage.setItem('fixture.external.version', '2.0.0'))
  await install()
  await card.getByText('Version 2.0.0 · External', { exact: true }).waitFor()
  await card.getByRole('button', { name: 'Restore version 1.0.0' }).click()
  await card.getByText('Version 1.0.0 · External', { exact: true }).waitFor()
  await enabled.check()
  await card.getByRole('button', { name: 'Open Focus Notes', exact: true }).click()
  await frame.getByRole('textbox', { name: 'Your note' }).waitFor()
  assert.equal(await frame.getByRole('textbox', { name: 'Your note' }).inputValue(), 'Preserve this across replacement and reinstall')
  await settings()
  assert(!await card.getByRole('checkbox', { name: 'Show Focus Notes in menu' }).isChecked())
  assert.equal(await card.getByRole('combobox', { name: 'Menu section for Focus Notes' }).inputValue(), 'primary')
  pass('Disabled enablement survives reload; update and rollback preserve package preferences and menu overrides')

  await enabled.uncheck()
  await card.getByRole('button', { name: 'Uninstall Focus Notes' }).click()
  await card.waitFor({ state: 'detached' })
  await page.evaluate(() => window.__app.getState().setRailView('plugin:example.focus-notes/notes'))
  await page.getByText('The plugin for this saved destination is not installed.', { exact: true }).waitFor()
  await page.getByRole('button', { name: 'Manage plugins', exact: true }).click()
  await install()
  await enabled.check()
  await card.getByRole('button', { name: 'Open Focus Notes', exact: true }).click()
  await frame.getByRole('textbox', { name: 'Your note' }).waitFor()
  assert.equal(await frame.getByRole('textbox', { name: 'Your note' }).inputValue(), 'Preserve this across replacement and reinstall')
  pass('Uninstall removes contributions with saved-page recovery; reinstall restores scoped preferences')

  await settings(); await enabled.uncheck()
  await page.evaluate(() => { localStorage.setItem('fixture.external.version', '3.0.0'); localStorage.setItem('fixture.external.crash', 'yes') })
  await install()
  await enabled.check()
  await card.getByText('Status: failed', { exact: true }).waitFor()
  assert(!await enabled.isChecked())
  assert.equal(await page.locator('iframe[title="Focus Notes background"]').count(), 0)
  assert.equal(await page.evaluate(() => JSON.parse(localStorage.getItem('fixture.external.installed'))['example.focus-notes'].enabled), false)
  await page.getByRole('heading', { name: 'Plugins', exact: true }).waitFor()
  await card.getByRole('button', { name: 'Restore version 2.0.0' }).click()
  await card.getByText('Version 2.0.0 · External', { exact: true }).waitFor()
  pass('A crashing external background worker fails only its plugin, saves disablement and permits rollback from Settings')

  await page.evaluate(() => { localStorage.removeItem('fixture.external.crash'); localStorage.setItem('fixture.external.version', '4.0.0') })
  await review()
  await page.evaluate(() => localStorage.setItem('fixture.external.version', '5.0.0'))
  await page.getByRole('button', { name: 'Install reviewed package' }).click()
  await page.getByRole('alert').filter({ hasText: 'Package changed after review' }).waitFor()
  await card.getByText('Version 2.0.0 · External', { exact: true }).waitFor()
  pass('Changed package bytes after review cannot replace the installed version')
  await page.screenshot({ path: '.artifacts/plugins/external-settings.png' })
  assert.deepEqual(errors, [])
} finally {
  await writeFile('.artifacts/plugins/external-browser-results.json', JSON.stringify({ passed, errors,
    boundary: 'Real Settings, registry, sample pages, MessagePort bridge and dedicated worker; mocked package persistence IPC. Rust tests exercise real package files and SQLite.' }, null, 2))
  await browser.close()
}
