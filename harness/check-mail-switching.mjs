// Switching mailboxes, and what the Mail screen says while a sync is running.
//   npx vite --config vite.harness.config.ts   (then)   node harness/check-mail-switching.mjs
import assert from 'node:assert/strict'
const { chromium } = await import(process.env.PLAYWRIGHT_MODULE || 'playwright')
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM_PATH, headless: true })

const open = async () => {
  const page = await browser.newPage({ viewport: { width: 1280, height: 900 } })
  page.setDefaultTimeout(5000)
  await page.goto('http://localhost:5199/harness/mail-switching.html', { timeout: 60000 })
  const list = page.locator('main section').first()
  await list.getByText('slow inbox mail').first().waitFor({ timeout: 60000 })
  await page.evaluate(() => window.mailListed())
  const sidebar = page.locator('aside')
  return {
    page, list, sidebar,
    account: (name) => sidebar.getByText(`${name}@example.test`, { exact: true }),
    group: (name) => sidebar.getByRole('button', { name: new RegExp(`^${name}`) }),
    sync: async (p) => {
      await page.evaluate((v) => window.__emit('mail:syncing', v), p)
      await page.waitForTimeout(120)
    },
    delays: (d) => page.evaluate((v) => window.mailDelays(v), d),
    shows: (text) => list.getByText(text, { exact: true }).count().then((n) => n > 0),
  }
}
const idle = { running: false, account_id: 0, address: '', position: 0, accounts: 0, waiting: [], stage: '', folder: '', done: 0, total: 0, results: null }
const progress = (p) => ({ ...idle, running: true, account_id: 4, address: 'new@example.test', position: 3, accounts: 4, waiting: [3], ...p })
const failure = { id: 1, kind: 'mail', title: 'Sync failed for broken@example.test', detail: 'Google refused', ok: false, ref_id: 1, project_name: '', ts: 1 }

const checks = {
  'a late reply for the mailbox you left does not replace the one you opened': async (m) => {
    await m.delays({ 'account:2': 500, 'account:3': 20 })
    await m.account('slow').click()
    await m.account('quick').click()
    await m.page.waitForTimeout(900)
    assert.equal(await m.shows('quick inbox mail'), true, 'quick account mail is missing')
    assert.equal(await m.shows('slow inbox mail'), false, 'mail from the account that was left came back')
  },
  'mail from the previous mailbox is not shown under the new one while it loads': async (m) => {
    await m.delays({ 'account:3': 900 })
    await m.account('quick').click()
    await m.page.waitForTimeout(250)
    assert.equal(await m.shows('slow inbox mail'), false, 'the previous mailbox is still on screen')
    assert.equal(await m.shows('Loading mail…'), true, 'nothing says the mailbox is loading')
  },
  'a mailbox opened before comes back at once, however busy the database is': async (m) => {
    await m.account('quick').click()
    await m.list.getByText('quick inbox mail').first().waitFor()
    await m.account('slow').click()
    await m.list.getByText('slow inbox mail').first().waitFor()
    await m.delays({ 'account:3': 2000 })
    await m.account('quick').click()
    await m.page.waitForTimeout(150)
    assert.equal(await m.shows('quick inbox mail'), true, 'mail already on this machine was not shown')
    assert.equal(await m.shows('slow inbox mail'), false, 'the previous mailbox is still on screen')
  },
  'a mailbox shown from memory still picks up mail that has arrived since': async (m) => {
    await m.account('quick').click()
    await m.list.getByText('quick inbox mail').first().waitFor()
    await m.account('slow').click()
    await m.list.getByText('slow inbox mail').first().waitFor()
    await m.page.evaluate(() => window.mailArrives('just arrived'))
    await m.account('quick').click()
    await m.list.getByText('just arrived').first().waitFor({ timeout: 1000 })
  },
  'the list does not wait for the numbers beside the folders': async (m) => {
    await m.delays({ counts: 2000 })
    await m.account('quick').click()
    await m.list.getByText('quick inbox mail').first().waitFor({ timeout: 500 })
  },
  'opening Sent asks for Sent, not for Inbox first': async (m) => {
    await m.group('Sent').click()
    await m.list.getByText('quick sent mail').first().waitFor()
    assert.deepEqual((await m.page.evaluate(() => window.mailListed())).map((q) => q.group), ['sent'])
  },
  'an account chosen while a label is open shows that account, not an empty label': async (m) => {
    await m.sidebar.getByRole('button', { name: /^Labels/ }).click()
    await m.sidebar.getByRole('button', { name: /^Love/ }).click()
    await m.list.getByText('broken label mail').first().waitFor()
    await m.account('quick').click()
    await m.page.waitForTimeout(300)
    assert.equal(await m.shows('quick inbox mail'), true, 'the account opened on a label it does not have')
  },
  'an empty healthy account is not blamed on another account': async (m) => {
    await m.account('new').click()
    await m.page.waitForTimeout(300)
    assert.doesNotMatch(await m.list.innerText(), /broken@example\.test/)
  },
  'the account that failed still says so when it is the one selected': async (m) => {
    await m.account('broken').click()
    await m.page.waitForTimeout(300)
    assert.match(await m.list.innerText(), /broken@example\.test could not sync/)
  },
  'one account failing does not stop the spinner while the rest still sync': async (m) => {
    await m.sidebar.getByRole('button', { name: 'sync', exact: true }).click()
    await m.page.evaluate((a) => window.__emit('activity:new', a), failure)
    await m.page.waitForTimeout(150)
    assert.equal(await m.sidebar.getByRole('button', { name: 'syncing…', exact: true }).count(), 1)
    await m.page.evaluate(() => window.mailFinishSync())
    await m.sidebar.getByRole('button', { name: 'sync', exact: true }).waitFor()
  },
  'pressing sync shows progress before the backend has said anything': async (m) => {
    await m.sidebar.getByRole('button', { name: 'sync', exact: true }).click()
    await m.list.getByRole('progressbar').waitFor({ timeout: 500 })
  },
  'progress names the account, its place in the queue, the folder and the count': async (m) => {
    await m.list.getByTitle('Fetch new mail').click()
    await m.sync(progress({ stage: 'saving', folder: 'INBOX', done: 50, total: 200 }))
    const text = await m.list.innerText()
    assert.match(text, /Syncing new@example\.test/)
    assert.match(text, /3 of 4/)
    assert.match(text, /Saving Inbox: 50 of 200/)
    assert.equal(await m.list.getByRole('progressbar').getAttribute('aria-valuenow'), '25')
    if (process.env.SHOT) await m.page.screenshot({ path: `${process.env.SHOT}/progress.png` })
  },
  'account rows say which is syncing and which are waiting, until it ends': async (m) => {
    await m.sync(progress({ stage: 'connecting' }))
    assert.match(await m.sidebar.innerText(), /new@example\.test\s+syncing now/)
    assert.match(await m.sidebar.innerText(), /quick@example\.test\s+waiting to sync/)
    await m.sync({ ...idle, results: [] })
    assert.match(await m.sidebar.innerText(), /new@example\.test\s+never synced/)
  },
  'the end says what arrived and which account failed, and stays until dismissed': async (m) => {
    await m.sync(progress({ stage: 'connecting' }))
    await m.sync({ ...idle, results: [
      { account_id: 1, address: 'broken@example.test', count: 0, error: 'Google refused the sign-in.' },
      { account_id: 3, address: 'quick@example.test', count: 5, error: '' },
    ] })
    const text = await m.list.innerText()
    assert.match(text, /1 of 2 accounts could not sync/)
    assert.match(text, /5 new messages/)
    assert.match(text, /broken@example\.test: Google refused the sign-in\./)
    assert.equal(await m.list.getByRole('progressbar').count(), 0)
    if (process.env.SHOT) await m.page.screenshot({ path: `${process.env.SHOT}/failed.png` })
    await m.list.getByRole('button', { name: 'Dismiss sync result' }).click()
    assert.doesNotMatch(await m.list.innerText(), /could not sync/)
  },
  'a sync with nothing new still says it finished': async (m) => {
    await m.sync(progress({ stage: 'connecting' }))
    await m.sync({ ...idle, results: [{ account_id: 3, address: 'quick@example.test', count: 0, error: '' }] })
    assert.match(await m.list.innerText(), /Sync finished\s+No new messages/)
  },
  'one sync ending while another runs does not end the progress': async (m) => {
    await m.sync(progress({ stage: 'connecting' }))
    await m.sync({ ...idle, running: true, results: [{ account_id: 3, address: 'quick@example.test', count: 0, error: '' }] })
    assert.equal(await m.list.getByRole('progressbar').count(), 1)
  },
}

let failed = 0
try {
  // Each check has its own page, so they are independent and can overlap.
  const results = await Promise.all(Object.entries(checks).map(async ([name, run]) => {
    const m = await open()
    const errors = []
    m.page.on('pageerror', (e) => errors.push(e.message))
    try {
      await run(m)
      assert.deepEqual(errors, [])
      return `ok    ${name}`
    } catch (e) {
      failed++
      return `FAIL  ${name}\n        ${String(e.message).split('\n')[0]}`
    }
  }))
  console.log(results.join('\n'))
} finally {
  await browser.close()
}
console.log(failed ? `${failed} failed` : 'all passed')
process.exitCode = failed ? 1 : 0
