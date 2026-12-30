import assert from 'node:assert/strict'
import { mkdir, writeFile } from 'node:fs/promises'
import { chromium } from 'playwright'
const browser = await chromium.launch({
  headless: true,
  executablePath:
    process.env.CHROMIUM_PATH ||
    (process.platform === 'win32'
      ? 'C:/Program Files/Google/Chrome/Application/chrome.exe'
      : undefined),
})
const ctx = await browser.newContext({ viewport: { width: 1440, height: 960 } })
const page = await ctx.newPage()
const errors = [],
  external = [],
  passes = []
page.on('pageerror', (e) => errors.push(e.message))
page.on('request', (r) => {
  if (
    !r.url().startsWith('http://127.0.0.1:5188') &&
    !r.url().startsWith('data:') &&
    !r.url().startsWith('blob:')
  )
    external.push(r.url())
})
const base = 'http://127.0.0.1:5188/'
const root = '.artifacts/astryx'
await mkdir(root, { recursive: true })
const pass = (s) => {
  passes.push(s)
  console.log('PASS: ' + s)
}
const open = async (name) => {
  await page
    .getByRole('navigation', { name: 'Primary navigation' })
    .getByRole('button', { name, exact: true })
    .click()
  await page.getByRole('heading', { name, exact: true, level: 1 }).waitFor()
}
try {
  await page.goto(base)
  await page.getByRole('heading', { name: 'Today', exact: true }).waitFor()
  await page.screenshot({ path: root + '/today-dark.png', fullPage: true })
  for (const n of [
    'Today',
    'Work',
    'Chat',
    'Spaces',
    'Inbox',
    'Mail',
    'Calendar',
    'GitHub',
    'Agents',
    'Integrations',
    'Databases',
    'Operations',
    'Machine',
    'Stash',
    'Explore',
    'Analytics',
  ])
    await open(n)
  pass('All 16 bundled destinations render through the shared navigation')
  await open('Work')
  await page.getByRole('button', { name: /Verify plugin lifecycle/ }).click()
  await page.screenshot({ path: root + '/work-dark.png', fullPage: true })
  await page.getByRole('button', { name: 'New task', exact: true }).click()
  await page
    .getByPlaceholder('What needs doing?')
    .fill('Preview lifecycle test')
  await page.getByRole('button', { name: 'Create task', exact: true }).click()
  await page.getByRole('button', { name: /Preview lifecycle test/ }).click()
  await page.getByRole('button', { name: 'Start preview task' }).click()
  await page.getByRole('button', { name: 'Request review' }).click()
  await page.getByRole('button', { name: 'Review in Inbox' }).click()
  await page.getByRole('button', { name: 'Approve preview' }).click()
  await page.getByRole('tab', { name: 'Resolved' }).click()
  await page
    .getByText('Preview lifecycle test', { exact: true })
    .first()
    .waitFor()
  pass('Create task → run → request review → approve → resolved')
  await page.keyboard.press('Control+k')
  await page.getByPlaceholder('Jump to a page…').fill('settings')
  await page.keyboard.press('Enter')
  await page
    .getByRole('heading', { name: 'Settings', exact: true, level: 1 })
    .waitFor()
  await page.getByRole('button', { name: 'Plugins', exact: true }).click()
  await page.getByRole('heading', { name: 'Installed plugins' }).waitFor()
  await page.getByRole('switch', { name: 'Enable Mail', exact: true }).click()
  assert.equal(
    await page
      .getByRole('navigation')
      .getByRole('button', { name: 'Mail', exact: true })
      .count(),
    0,
  )
  await page.getByRole('switch', { name: 'Enable Mail', exact: true }).click()
  assert.equal(
    await page
      .getByRole('navigation')
      .getByRole('button', { name: 'Mail', exact: true })
      .count(),
    1,
  )
  await page.locator('main').evaluate((el) => (el.scrollTop = 0))
  await page.getByRole('button', { name: 'Dismiss notification' }).click()
  await page.screenshot({ path: root + '/plugins-dark.png', fullPage: true })
  pass('Command search and plugin enable/disable update navigation')
  await page
    .getByRole('button', { name: 'Details for Mail', exact: true })
    .click()
  await page
    .getByRole('switch', { name: 'Show Mail in navigation', exact: true })
    .click()
  assert.equal(
    await page
      .getByRole('navigation')
      .getByRole('button', { name: 'Mail', exact: true })
      .count(),
    0,
  )
  assert.equal(
    await page
      .getByRole('switch', { name: 'Enable Mail', exact: true })
      .isChecked(),
    true,
  )
  await page
    .getByRole('switch', { name: 'Show Mail in navigation', exact: true })
    .click()
  pass('Menu visibility is independent of plugin enablement')
  await page.getByRole('button', { name: 'Switch to light mode' }).click()
  await open('Today')
  await page.screenshot({ path: root + '/today-light.png', fullPage: true })
  await open('Mail')
  await page.screenshot({ path: root + '/mail-light.png', fullPage: true })
  await page.getByRole('button', { name: 'Compose', exact: true }).click()
  await page.getByLabel('Subject', { exact: true }).fill('Synthetic draft')
  await page.getByLabel('Message', { exact: true }).fill('Nothing sent')
  await page.getByRole('button', { name: 'Save preview draft' }).click()
  await page.getByRole('button', { name: /Synthetic draft/ }).waitFor()
  pass('Mail draft saved in preview without external request')
  await open('Chat')
  await page
    .getByRole('textbox', { name: 'Message', exact: true })
    .fill('A synthetic message')
  await page.getByRole('button', { name: 'Send', exact: true }).click()
  await page.getByText('A synthetic message', { exact: true }).waitFor()
  pass('Light theme and preview chat work')
  await open('Spaces')
  await page.getByRole('button', { name: 'Open terminal' }).click()
  await page
    .getByRole('textbox', { name: 'Example command' })
    .fill('echo preview')
  await page.getByRole('button', { name: 'Simulate' }).click()
  await page.getByText(/No command executed/).waitFor()
  pass('Workspace terminal is explicitly simulated')
  await open('Today')
  await page.getByRole('button', { name: /PageUsher 1 queued item/ }).click()
  assert.equal(
    await page.getByLabel('Workspace project').inputValue(),
    'PageUsher',
  )
  pass('Project link opens correct workspace')
  await page.setViewportSize({ width: 390, height: 844 })
  await open('Today')
  assert(
    await page.evaluate(
      () => document.documentElement.scrollWidth <= innerWidth,
    ),
    'mobile document overflows',
  )
  await page.screenshot({ path: root + '/today-mobile.png', fullPage: true })
  pass('Narrow viewport has no document-level horizontal overflow')
  assert.deepEqual(errors, [])
  assert.deepEqual(external, [])
  pass('No browser exceptions or remote requests')
} finally {
  await writeFile(
    root + '/results.json',
    JSON.stringify({ passes, errors, external }, null, 2),
  )
  await browser.close()
}
