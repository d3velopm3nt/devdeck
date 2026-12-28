// The real Mail sidebar, list and store against a backend whose replies can be
// made slow. Switching mailboxes only goes wrong when replies arrive late or
// out of order, which a mock that answers instantly can never show.
import { createRoot } from 'react-dom/client'
import { MailSidebar } from '../src/components/MailSidebar'
import { MailView } from '../src/components/MailView'
import * as ipc from '../src/lib/ipc'
import { useApp } from '../src/store'
import { SEED } from './seed'
import '../src/index.css'

const base = {
  kind: 'imap', imap_host: 'mail.example', imap_port: 993, smtp_host: 'mail.example', smtp_port: 465,
  username: '', signature: '', is_default: false, created_at: 1, has_password: true, auth: 'password', space: '',
}
const accounts = [
  { ...base, id: 1, name: 'broken', address: 'broken@example.test', sort: 0, last_sync: 1, last_error: 'Google refused the sign-in (deleted_client).' },
  { ...base, id: 2, name: 'slow', address: 'slow@example.test', sort: 1, last_sync: 1, last_error: '' },
  { ...base, id: 3, name: 'quick', address: 'quick@example.test', sort: 2, last_sync: 1, last_error: '' },
  { ...base, id: 4, name: 'new', address: 'new@example.test', sort: 3, last_sync: 0, last_error: '' },
]
const message = (id: number, account_id: number, mailbox: string, subject: string) => ({
  id, account_id, uid: id, message_id: `<${id}@example.test>`, thread_key: subject, mailbox,
  from_name: 'Sender', from_addr: 'sender@example.test', to_addrs: '', cc_addrs: '', subject, preview: '',
  ts: Date.now() - id * 1000, unread: false, flagged: false, is_bot: false, contact_id: null, node_id: null,
  account_address: accounts.find((a) => a.id === account_id)!.address, attachments: 0,
})
const messages = [
  message(20, 2, 'INBOX', 'slow inbox mail'), message(21, 2, 'Sent', 'slow sent mail'),
  message(30, 3, 'INBOX', 'quick inbox mail'), message(31, 3, 'Sent', 'quick sent mail'),
  message(32, 3, 'Drafts', 'quick draft mail'), message(10, 1, 'Love', 'broken label mail'),
]
const boxes: Record<string, string> = { inbox: 'INBOX', sent: 'Sent', drafts: 'Drafts', archive: 'Archive' }

type Query = { group: string; label: string | null; account_id: number | null }
const listed: Query[] = []
const delays: Record<string, number> = {}
const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms))
let finishSync: (() => void) | null = null

const seedCounts = SEED.mail_counts
Object.assign(SEED, {
  mail_accounts_list: () => accounts,
  mail_counts: async () => {
    await wait(delays.counts ?? 0)
    return seedCounts()
  },
  mail_contacts_list: () => [],
  mail_labels: () => [{ id: 1, account_id: 1, remote: 'Love', name: 'Love', messages: 1, synced_at: 1 }],
  mail_body: async (a?: Record<string, unknown>) => {
    await wait(delays.body ?? 0)
    return { id: a?.id, body_text: 'body', body_html: '', raw_headers: '', attachments: [] }
  },
  mail_list: async (a?: Record<string, unknown>) => {
    const q = { ...(a?.query as Query) }
    listed.push(q)
    await wait(delays[`account:${q.account_id}`] ?? delays[`group:${q.group}`] ?? 0)
    const box = q.label || boxes[q.group]
    return messages.filter((m) => m.mailbox === box && (q.account_id == null || m.account_id === q.account_id))
  },
  mail_sync: () => new Promise((resolve) => { finishSync = () => resolve(0) }),
})

Object.assign(window, {
  mailDelays: (next: Record<string, number>) => {
    for (const key of Object.keys(delays)) delete delays[key]
    Object.assign(delays, next)
  },
  mailListed: () => listed.splice(0),
  mailArrives: (subject: string) => messages.push(message(39, 3, 'INBOX', subject)),
  mailFinishSync: () => finishSync?.(),
})

void ipc.onActivity((a) => useApp.getState().pushActivity(a))
void ipc.onMailSync?.((p) => useApp.getState().ingestMailSync(p))

void Promise.all([
  useApp.getState().refreshMailAccounts(),
  useApp.getState().refreshMail(),
  useApp.getState().refreshMailLabels(),
]).then(() =>
  createRoot(document.getElementById('root')!).render(
    <div style={{ height: '100vh', display: 'flex' }}>
      <aside style={{ width: 260 }}><MailSidebar /></aside>
      <main style={{ flex: 1, minWidth: 0 }}><MailView /></main>
    </div>,
  ),
)
