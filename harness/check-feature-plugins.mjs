import assert from 'node:assert/strict'
import { mkdir, writeFile } from 'node:fs/promises'

const { chromium } = await import(process.env.PLAYWRIGHT_MODULE || 'playwright')
const browser = await chromium.launch({ headless: true, executablePath: process.env.CHROMIUM_PATH })
const page = await browser.newPage({ viewport: { width: 1440, height: 1050 } })
const base = process.env.HARNESS_URL || 'http://127.0.0.1:5199'
const passed = [], errors = []
const pass = value => { passed.push(value); console.log('PASS:', value) }
page.on('pageerror', error => errors.push(error.message))
const openSettings = async () => {
  await page.evaluate(() => { window.__app.getState().setSettingsTab('plugins'); window.__app.getState().setRailView('settings') })
  await page.getByRole('heading', { name: 'Plugins', exact: true }).waitFor()
}
const ready = async feature => {
  await page.waitForFunction(id => window.__plugins.getSnapshot().plugins.find(p => p.manifest.id === id)?.status === 'ready', feature.id)
  await page.waitForFunction(() => {
    const main = document.querySelector('main')
    return main && main.innerText.trim() && !main.innerText.includes('Loading feature…')
  })
  const failures = await page.evaluate(() => window.__plugins.getSnapshot().plugins.filter(p => p.status === 'failed').map(p => ({ name: p.manifest.name, error: p.error })))
  assert.equal(await page.getByRole('heading', { name: 'Plugin page unavailable', exact: true }).count(), 0, `${feature.title}: ${JSON.stringify(failures)}`)
}
await mkdir('.artifacts/plugins', { recursive: true })
try {
  await page.addInitScript(() => {
    if (!sessionStorage.getItem('features-seeded')) {
      localStorage.setItem('devdeck.railView', 'settings')
      localStorage.setItem('devdeck.settings.tab', 'plugins')
      localStorage.setItem('devdeck.rail.expanded', '1')
      localStorage.setItem('devdeck.rail.toolsOpen', '1')
      sessionStorage.setItem('features-seeded', '1')
    }
  })
  await page.goto(`${base}/harness/plugins.html`)
  await openSettings()
  await page.waitForFunction(() => window.__plugins.getSnapshot().plugins.every(p => p.status === 'ready'))
  const features = await page.evaluate(() => window.__featureCatalogue)
  assert.equal(features.length, 15)
  assert.equal(await page.getByRole('region', { name: / plugin$/ }).count(), 17)
  await page.getByRole('searchbox', { name: 'Find plugins' }).fill('Mail')
  assert.equal(await page.getByRole('region', { name: / plugin$/ }).count(), 1)
  await page.getByRole('searchbox', { name: 'Find plugins' }).fill('')
  pass('all 17 bundled plugins appear in searchable Settings')

  // Exercise each real component, its legacy links and disable/re-enable from Settings.
  for (const feature of features) {
    await page.evaluate(id => window.__plugins.executeCommand(`${id}/open`), feature.id)
    await ready(feature)
    assert.equal(await page.evaluate(() => window.__app.getState().railView), feature.route)
    await page.evaluate(id => window.__plugins.setEnabled(id, false), feature.id)
    await page.getByRole('heading', { name: 'Plugin page unavailable', exact: true }).waitFor()
    assert.equal(await page.getByRole('navigation', { name: 'Primary navigation' }).getByRole('button', { name: feature.title, exact: true }).count(), 0)
    await page.evaluate(route => window.__app.getState().setRailView(route), feature.route)
    await page.getByRole('heading', { name: 'Plugin page unavailable', exact: true }).waitFor()
    await page.getByRole('button', { name: 'Manage plugins', exact: true }).click()
    const card = page.getByRole('region', { name: `${feature.title} plugin`, exact: true })
    await card.getByRole('checkbox', { name: `Enable ${feature.title}`, exact: true }).check()
    await card.getByText('Status: ready', { exact: true }).waitFor()
    await card.getByRole('button', { name: `Open ${feature.title}`, exact: true }).click()
    await ready(feature)
    pass(`${feature.title}: real view, legacy route, disable recovery and Settings re-enable`)
  }

  await openSettings()
  await page.getByRole('searchbox', { name: 'Find plugins' }).fill('devdeck.work')
  await page.getByRole('combobox', { name: 'Menu section for Work', exact: true }).selectOption('shared')
  await page.getByRole('spinbutton', { name: 'Menu order for Work', exact: true }).fill('-5')
  await page.getByRole('button', { name: 'Save order for Work', exact: true }).click()
  await page.waitForFunction(() => window.__plugins.getSnapshot().navigation.find(p => p.route === 'team')?.order === -5)
  await page.reload(); await openSettings()
  assert.equal(await page.getByRole('combobox', { name: 'Menu section for Work', exact: true }).inputValue(), 'shared')
  await page.getByRole('combobox', { name: 'Menu section for Work', exact: true }).selectOption('primary')
  await page.getByRole('button', { name: 'Reset menu for Work', exact: true }).click()
  pass('former fixed Main entries can move between Main, Shared and Tools and retain overrides across reloads')

  // An open document cannot bypass its feature's disable state.
  await page.waitForFunction(() => window.__dockApi() != null)
  await page.evaluate(() => {
    window.__openDocument('fixture-chat', 'assistant-thread', 'Fixture chat')
    window.__app.getState().setRailView('projects')
  })
  await page.getByRole('heading', { name: 'Chat', exact: true }).waitFor()
  const dockBefore = await page.evaluate(() => window.__dockApi().panels.map(p => p.id))
  await page.evaluate(() => window.__plugins.setEnabled('devdeck.chat', false))
  await page.getByText('Chat is disabled.', { exact: true }).waitFor()
  assert.deepEqual(await page.evaluate(() => window.__dockApi().panels.map(p => p.id)), dockBefore)
  await page.evaluate(() => window.__plugins.setEnabled('devdeck.chat', true))
  await page.getByRole('heading', { name: 'Chat', exact: true }).waitFor()
  pass('saved document views respect feature disablement without removing their tabs')

  await page.evaluate(() => window.__plugins.setEnabled('devdeck.spaces', false))
  await page.getByText('Workspace is disabled.', { exact: true }).waitFor()
  await page.waitForFunction(() => window.__dockApi() === null)
  await page.evaluate(() => window.__plugins.setEnabled('devdeck.spaces', true))
  await page.getByRole('heading', { name: 'Chat', exact: true }).waitFor()
  assert.deepEqual(await page.evaluate(() => window.__dockApi().panels.map(p => p.id)), dockBefore)
  pass('disabling Spaces flushes the dock layout and restores documents on re-enable')

  await page.evaluate(() => window.__app.getState().openCompose({ account_id: 1, to: 'fixture@example.test', subject: 'Unsent plugin draft' }))
  await page.getByText('New message', { exact: true }).waitFor()
  await page.evaluate(() => window.__plugins.setEnabled('devdeck.mail', false))
  await page.getByText('New message', { exact: true }).waitFor({ state: 'hidden' })
  assert.equal(await page.evaluate(() => window.__app.getState().mailCompose.subject), 'Unsent plugin draft')
  await page.evaluate(() => window.__plugins.setEnabled('devdeck.mail', true))
  await page.getByText('New message', { exact: true }).waitFor()
  await page.evaluate(() => window.__app.getState().closeCompose())
  pass('Mail disablement unmounts its dialogs while preserving an unsent draft')

  // Disabling every optional interface must preserve a usable shell, including after reload.
  await openSettings()
  await page.evaluate(async () => {
    for (const plugin of window.__plugins.getSnapshot().plugins) await window.__plugins.setEnabled(plugin.manifest.id, false)
  })
  await page.reload(); await openSettings()
  assert(await page.getByRole('navigation', { name: 'Primary navigation' }).getByRole('button', { name: 'Settings', exact: true }).isVisible())
  assert.equal(await page.getByRole('navigation', { name: 'Primary navigation' }).getByRole('button', { name: 'Today', exact: true }).count(), 0)
  assert.equal(await page.evaluate(() => window.__plugins.getSnapshot().pages.length), 0)
  assert.equal(await page.evaluate(() => window.__featureCalls.mail_accounts_list ?? 0), 0)
  assert.equal(await page.evaluate(() => window.__dockApi() == null), true)
  await page.getByRole('searchbox', { name: 'Find plugins' }).fill('Mail')
  await page.getByRole('checkbox', { name: 'Enable Mail', exact: true }).check()
  await page.getByRole('button', { name: 'Open Mail', exact: true }).click()
  await ready(features.find(f => f.route === 'mail'))
  await page.waitForFunction(() => window.__featureCalls.mail_accounts_list > 0)
  pass('all plugins can stay disabled across restart; Settings recovers Mail without bootstrapping disabled features')
  await openSettings()
  await page.screenshot({ path: '.artifacts/plugins/all-features-settings.png' })
  assert.deepEqual(errors, [])
} finally {
  await writeFile('.artifacts/plugins/feature-results.json', JSON.stringify({ passed, errors, boundary: 'Real shell and feature views; mocked native IPC. Native lifecycle and child cancellation are tested separately in Rust.' }, null, 2))
  await browser.close()
}
