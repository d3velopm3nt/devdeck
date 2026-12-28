import { FilterTabs } from './ui/DesignSystem'
// Mail — the reading surface: a thread list and a reader, the same shape as
// Stash's vault. The reader shows what actually arrived: the rendered HTML
// body, its attachments, the raw headers, and whatever the assistant has said
// about the thread.

import { useEffect, useMemo, useRef, useState } from 'react'
import { openUrl } from '../lib/ipc'
import { inspectMailLink } from '../lib/mailLinks'
import { useApp } from '../store'
import { MailPaneSwitch } from './MailPaneSwitch'
import { MailSyncStatus } from './MailSyncStatus'
import { Icon, type IconName } from '../lib/icons'
import { fmtAgo } from '../lib/time'
import type { MailChip, MailMessage } from '../lib/types'

const CHIPS: Array<{ key: MailChip; label: string }> = [
  { key: 'all', label: 'All' },
  { key: 'unread', label: 'Unread' },
  { key: 'flagged', label: 'Flagged' },
  { key: 'files', label: 'Has files' },
]

type Tab = 'message' | 'files' | 'source' | 'assistant'

const fmtBytes = (n: number) =>
  n < 1024 ? `${n} B` : n < 1024 * 1024 ? `${(n / 1024).toFixed(0)} KB` : `${(n / 1048576).toFixed(1)} MB`

/** Initials for the avatar. Falls back to the address when there is no name —
 *  a blank circle tells you nothing about who mailed you. */
function initials(name: string, addr: string): string {
  const src = name.trim() || addr.trim()
  const parts = src.split(/[\s@._-]+/).filter(Boolean)
  if (parts.length === 0) return '?'
  if (parts.length === 1) return parts[0].slice(0, 2).toUpperCase()
  return (parts[0][0] + parts[1][0]).toUpperCase()
}

/** Deterministic tint per sender, so the same person keeps the same colour.
 *  These are alpha-tinted status hues, which read on both themes. */
const TINTS = ['#38bdf8', '#a78bfa', '#4ade80', '#fbbf24', '#f87171', '#818cf8']
const tintFor = (key: string) => {
  let h = 0
  for (let i = 0; i < key.length; i++) h = (h * 31 + key.charCodeAt(i)) >>> 0
  return TINTS[h % TINTS.length]
}

function Avatar({ msg, size = 24 }: { msg: MailMessage; size?: number }) {
  const tint = tintFor(msg.from_addr || msg.from_name)
  return (
    <span
      className="inline-flex shrink-0 items-center justify-center rounded-full font-mono font-bold"
      style={{
        height: size,
        width: size,
        background: `${tint}22`,
        color: tint,
        fontSize: size < 30 ? 9.5 : 11,
      }}
    >
      {initials(msg.from_name, msg.from_addr)}
    </span>
  )
}

function ThreadCard({
  msg,
  now,
  active,
  onClick,
  onFlag,
}: {
  msg: MailMessage
  now: number
  active: boolean
  onClick: () => void
  onFlag: () => void
}) {
  return (
    <button
      className={`mb-1.5 block w-full rounded-lg border px-3 py-2.5 text-left ${
        active ? 'border-accent/50 bg-raise' : 'border-line bg-panel hover:border-line3'
      }`}
      onClick={onClick}
    >
      <div className="mb-1.5 flex items-center gap-2">
        <Avatar msg={msg} />
        <span
          className={`truncate text-[12.5px] ${msg.unread ? 'font-semibold text-ink' : 'text-body'}`}
        >
          {msg.from_name || msg.from_addr}
        </span>
        {msg.is_bot && <Icon name="bot" size={11} className="shrink-0 text-viol" />}
        <span
          role="button"
          tabIndex={-1}
          title={msg.flagged ? 'Remove flag' : 'Flag this message'}
          className={`shrink-0 ${msg.flagged ? 'text-warn' : 'text-faint hover:text-warn'}`}
          onClick={(e) => {
            e.stopPropagation()
            onFlag()
          }}
        >
          <Icon name="star" size={11} />
        </span>
        <span className="ml-auto shrink-0 font-mono text-[9.5px] text-muted">
          {fmtAgo(msg.ts, now)}
        </span>
      </div>
      <div
        className={`mb-0.5 truncate text-[12px] ${
          msg.unread ? 'font-semibold text-ink' : 'text-dim'
        }`}
      >
        {msg.subject || '(no subject)'}
      </div>
      <div className="truncate text-[11px] leading-[1.5] text-muted">{msg.preview}</div>
      <div className="mt-1.5 flex flex-wrap items-center gap-1.5">
        {msg.attachments > 0 && (
          <span className="inline-flex items-center gap-1 rounded-full border border-line2 px-1.5 py-[1px] font-mono text-[9.5px] text-muted">
            <Icon name="attachment" size={9} />
            {msg.attachments}
          </span>
        )}
        <span className="rounded-full px-1 font-mono text-[9.5px] text-faint">
          {msg.account_address}
        </span>
      </div>
    </button>
  )
}

/**
 * The HTML body, in a sandboxed frame with no scripts and no network.
 *
 * The sandbox blocks scripts, forms and pop-ups. Same-origin access is
 * only for the trusted parent to intercept clicks. The CSP
 * allows inline styles and `data:` images only. That is what blocks tracking
 * pixels — a remote image is a read receipt you never agreed to — and it is
 * why the mail cannot reach back into DevDeck.
 */
function HtmlBody({ html }: { html: string }) {
  const theme = useApp((s) => s.theme)
  // Some mail only renders on white. A newsletter that sets its own dark text
  // and no background is dark-on-dark here, and no amount of cleverness fixes
  // that from the outside — so the escape hatch is a button rather than a
  // heuristic that is wrong in a way nobody can see.
  const [forceLight, setForceLight] = useState(false)
  const dark = theme === 'dark' && !forceLight
  const [selectedUrl, setSelectedUrl] = useState<string | null>(null)
  const link = useMemo(() => typeof selectedUrl === 'string' ? inspectMailLink(selectedUrl) : null, [selectedUrl])
  const [linkError, setLinkError] = useState('')
  const [opening, setOpening] = useState(false)
  const [copyStatus, setCopyStatus] = useState('')
  const linkState = !link ? null : !link.canOpen
    ? { title: 'Blocked', symbol: '×', tone: 'border-err/40 bg-err/10 text-err' }
    : link.warnings.length
      ? { title: 'Use caution', symbol: '!', tone: 'border-warn/40 bg-warn/10 text-warn' }
      : { title: 'No obvious warnings', symbol: '✓', tone: 'border-ok/40 bg-ok/10 text-ok' }
  const dialog = useRef<HTMLDialogElement>(null)
  const removeFrameListeners = useRef<(() => void) | null>(null)

  useEffect(() => () => removeFrameListeners.current?.(), [])
  useEffect(() => {
    if (link && dialog.current && !dialog.current.open) dialog.current.showModal()
  }, [link])

  const preview = useMemo(() => {
    // Parse in an inert template. Do not give sender-provided links browser
    // destinations in the frame; the parent handles them after confirmation.
    const template = document.createElement('template')
    template.innerHTML = html
    template.content.querySelectorAll('base, meta, script, iframe, frame, object, embed, link, svg, math, template').forEach((el) => el.remove())
    const urls: string[] = []
    template.content.querySelectorAll('*').forEach((el) => {
      el.removeAttribute('data-devdeck-mail-link')
      for (const name of el.getAttributeNames()) {
        if (name.startsWith('on') || ['action', 'formaction', 'ping', 'download', 'target'].includes(name)) el.removeAttribute(name)
      }
      const href = el.getAttribute('href')
      el.removeAttribute('href')
      el.removeAttribute('xlink:href')
      if (el.localName === 'a' && href !== null) {
        el.setAttribute('href', '#')
        el.setAttribute('data-devdeck-mail-link', String(urls.push(href) - 1))
      }
    })
    return { html: template.innerHTML, urls }
  }, [html])

  function bindFrame(frame: HTMLIFrameElement) {
    removeFrameListeners.current?.()
    const inner = frame.contentDocument
    if (!inner) return
    const handle = (event: MouseEvent) => {
      const target = event.target as Element | null
      const anchor = target?.closest?.('a')
      if (!anchor) return
      event.preventDefault()
      if (!event.isTrusted) return
      const key = anchor.getAttribute('data-devdeck-mail-link')
      if (key === null || !/^\d+$/.test(key)) return
      const raw = preview.urls[Number(key)]
      if (raw === undefined) return
      setLinkError('')
      setCopyStatus('')
      setSelectedUrl(raw)
    }
    inner.addEventListener('click', handle, true)
    inner.addEventListener('auxclick', handle, true)
    removeFrameListeners.current = () => {
      inner.removeEventListener('click', handle, true)
      inner.removeEventListener('auxclick', handle, true)
    }
  }

  async function copyReviewedLink() {
    if (!link?.canOpen) return
    try {
      await navigator.clipboard.writeText(link.url)
      setCopyStatus('URL copied.')
    } catch {
      setCopyStatus('Could not copy automatically. You can select the URL above.')
    }
  }

  async function openReviewedLink() {
    if (!link?.canOpen || opening) return
    setOpening(true)
    setLinkError('')
    try {
      await openUrl(link.url)
      setSelectedUrl(null)
    } catch {
      setLinkError('Could not open the default browser.')
    } finally {
      setOpening(false)
    }
  }


  const doc = useMemo(() => {
    // Defaults only. Anything the sender styled itself still wins, which is
    // what keeps a marketing email that paints its own white table looking
    // exactly as it was designed.
    const ink = dark ? '#cbd5e1' : '#1f2430'
    const bg = dark ? '#0d1017' : '#fff'
    return (
      `<!doctype html><html><head><meta charset="utf-8">` +
      `<meta http-equiv="Content-Security-Policy" ` +
      `content="default-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src data:; base-uri 'none'; form-action 'none'">` +
      `<style>:root{color-scheme:${dark ? 'dark' : 'light'}}` +
      `body{margin:0;padding:4px;font-family:'Segoe UI',system-ui,sans-serif;` +
      `font-size:13px;line-height:1.65;color:${ink};background:${bg};}` +
      `a{color:${dark ? '#818cf8' : '#4f46e5'}}` +
      `img{max-width:100%;height:auto}table{max-width:100%}` +
      `</style></head><body>${preview.html}</body></html>`
    )
  }, [preview.html, dark])

  return (
    // Fills the height it is given instead of claiming a fixed 440px. A frame
    // that is shorter than its pane leaves a band of empty ground under every
    // message, and the mail scrolls inside a box while the box floats in
    // nothing -- two scrollbars, one of them pointless.
    <div className="relative flex min-h-0 flex-1 flex-col">
      <iframe
        title="Message body"
        sandbox="allow-same-origin"
        srcDoc={doc}
        onLoad={(event) => bindFrame(event.currentTarget)}
        className={`min-h-0 w-full flex-1 rounded-lg border border-line ${
          dark ? 'bg-page' : 'bg-white'
        }`}
      />
      {link && linkState && (
        <dialog
          ref={dialog}
          aria-labelledby="mail-link-review-title"
          className="m-auto w-[calc(100%-2rem)] max-h-[90vh] max-w-lg overflow-y-auto rounded-2xl border border-line bg-panel p-0 text-ink shadow-2xl backdrop:bg-black/60"
          onClose={() => setSelectedUrl(null)}
        >
          <div className="p-5 sm:p-6">
            <p className="mb-2 text-[10px] font-semibold uppercase tracking-widest text-muted">Email link review</p>
            <h3 id="mail-link-review-title" className="text-lg font-semibold">Open an email link?</h3>
            <div className={'mt-4 flex gap-3 rounded-xl border p-3 ' + linkState.tone}>
              <span aria-hidden="true" className="grid h-7 w-7 shrink-0 place-items-center rounded-full border border-current text-sm font-bold">{linkState.symbol}</span>
              <div>
                <p className="text-sm font-semibold">{linkState.title}</p>
                {link.warnings.length ? (
                  <ul className="mt-1 list-disc space-y-1 pl-4 text-xs leading-relaxed">
                    {link.warnings.map((warning) => <li key={warning}>{warning}</li>)}
                  </ul>
                ) : <p className="mt-1 text-xs leading-relaxed">Basic checks passed. This doesn’t verify the site or its redirects.</p>}
              </div>
            </div>
            <div className="mt-4 rounded-xl border border-line bg-page p-3">
              <div className="flex items-start justify-between gap-2">
                <div className="min-w-0">
                  <p className="text-[10px] font-semibold uppercase tracking-widest text-muted">Destination</p>
                  <p dir="ltr" className="mt-1 break-all text-sm font-semibold">{link.host || 'Unavailable'}</p>
                </div>
                {link.canOpen && (
                  <button type="button" onClick={() => void copyReviewedLink()} className="shrink-0 rounded-md border border-line px-2.5 py-1 text-xs hover:bg-hover">Copy URL</button>
                )}
              </div>
              <p className="mt-3 text-[10px] font-semibold uppercase tracking-widest text-muted">Full URL</p>
              <div dir="ltr" className="mt-1 max-h-36 select-text overflow-auto whitespace-pre-wrap break-all font-mono text-xs leading-relaxed text-body">
                {link.url || '(empty link)'}
              </div>
              {copyStatus && <p role="status" className="mt-2 text-xs text-muted">{copyStatus}</p>}
            </div>
            <details className="mt-4 rounded-xl border border-line bg-page/60 px-3 py-2.5">
              <summary className="cursor-pointer select-none text-sm font-medium">What was checked?</summary>
              <ul className="mt-2 max-h-44 divide-y divide-line overflow-y-auto">
                {link.checks.map((check) => (
                  <li key={check.label} className="space-y-1 py-2 text-xs">
                    <div className="flex items-baseline justify-between gap-3">
                      <span className="font-medium">{check.label}</span>
                      <span className={check.result === 'Passed' ? 'text-ok' : check.result === 'Warning' ? 'text-warn' : check.result === 'Blocked' ? 'text-err' : 'text-muted'}>{check.result}</span>
                    </div>
                    <p className="text-muted">{check.detail}</p>
                  </li>
                ))}
              </ul>
              <p className="mt-2 border-t border-line pt-2 text-xs text-muted">Not checked: site reputation, page contents, or where redirects actually lead. DevDeck didn’t contact the site.</p>
            </details>
            {linkError && <p role="alert" className="mt-2 text-sm text-warn">{linkError}</p>}
          </div>
          <div className="flex flex-wrap items-center justify-between gap-3 border-t border-line bg-page/60 px-5 py-4 sm:px-6">
            <p className="text-xs text-muted">{link.canOpen ? 'Opens in your default browser.' : 'DevDeck won’t open this link.'}</p>
            <div className="ml-auto flex gap-2">
              <button type="button" autoFocus onClick={() => dialog.current?.close()} className="rounded-lg border border-line px-3 py-2 text-sm hover:bg-hover">{link.canOpen ? 'Cancel' : 'Close'}</button>
              {link.canOpen && <button type="button" disabled={opening} onClick={() => void openReviewedLink()} className="rounded-lg border border-accent/40 bg-accent/15 px-3 py-2 text-sm font-semibold text-ink hover:bg-accent/25 disabled:opacity-50">{opening ? 'Opening…' : link.warnings.length ? 'Open anyway' : 'Open in browser'}</button>}
            </div>
          </div>
        </dialog>
      )}
      {theme === 'dark' && (
        <button
          onClick={() => setForceLight((v) => !v)}
          title="Some mail is only legible on white"
          className="absolute right-2 top-2 rounded border border-line2 bg-panel/90 px-2 py-0.5 text-[10.5px] text-muted hover:text-ink"
        >
          {forceLight ? 'Dark' : 'Light'}
        </button>
      )}
    </div>
  )
}

function Tabs({
  tab,
  setTab,
  files,
  notes,
}: {
  tab: Tab
  setTab: (t: Tab) => void
  files: number
  notes: number
}) {
  const items: Array<{ key: Tab; label: string }> = [
    { key: 'message', label: 'Message' },
    { key: 'files', label: `Attachments · ${files}` },
    { key: 'source', label: 'Source' },
    { key: 'assistant', label: notes > 0 ? `Assistant · ${notes}` : 'Assistant' },
  ]
  return (
<div className="ds-view-switch"><FilterTabs label="Message views" value={tab} onChange={setTab} options={items.map(it => ({id:it.key,label:it.label,icon:it.key==='message'?'mail':it.key==='files'?'attachment':it.key==='source'?'code':'ai'}))}/></div>
  )
}

function AssistantPane() {
  const mailNotes = useApp((s) => s.mailNotes)
  const setAssistantStatus = useApp((s) => s.setAssistantStatus)

  if (mailNotes.length === 0) {
    return (
      <div className="rounded-lg border border-line bg-panel px-3.5 py-3 text-[12px] leading-[1.6] text-muted">
        Nothing from the assistant on this thread yet. Summaries and drafts are
        recorded here when you ask for them — thread text only leaves this
        machine when you do, never on sync.
      </div>
    )
  }

  const STYLE: Record<string, { icon: IconName; label: string }> = {
    summary: { icon: 'example', label: 'Thread summary' },
    draft: { icon: 'edit', label: 'Suggested reply' },
    action: { icon: 'check', label: 'Action' },
  }

  return (
    <div className="space-y-2">
      {mailNotes.map((n) => {
        const s = STYLE[n.kind] ?? STYLE.summary
        const settled = n.status !== 'new'
        return (
          <div
            key={n.id}
            className="rounded-lg border border-indigo-500/30 border-l-[3px] border-l-indigo-500 bg-accent/5 px-3.5 py-3"
          >
            <div className="mb-2 flex items-center gap-2">
              <Icon name={s.icon} size={13} className="text-accent" />
              <span className="text-[12px] font-semibold text-ink">{s.label}</span>
              <span className="ml-auto font-mono text-[9.5px] text-muted">{n.status}</span>
            </div>
            <div className="whitespace-pre-wrap text-[12.5px] leading-[1.7] text-body">{n.body}</div>
            {!settled && (
              <div className="mt-2.5 flex gap-1.5">
                <button
                  className="btn-primary text-[11.5px]"
                  onClick={() => void setAssistantStatus(n.id, 'accepted')}
                >
                  Accept
                </button>
                <button
                  className="btn-ghost text-[11.5px]"
                  onClick={() => void setAssistantStatus(n.id, 'dismissed')}
                >
                  Dismiss
                </button>
              </div>
            )}
          </div>
        )
      })}
    </div>
  )
}

export function MailView() {
  const {
    mailMessages,
    mailQuery,
    mailSelectedId,
    mailBody,
    mailNotes,
    mailSyncing,
    mailLoading,
    mailError,
    clearMailError,
    mailAccounts,
    setMailQuery,
    selectMailMessage,
    toggleMailFlag,
    archiveMailMessage,
    deleteMailMessage,
    replyToSelected,
    syncMail,
    openMailAccountEditor,
  } = useApp()

  const [tab, setTab] = useState<Tab>('message')
  const now = Date.now()
  const selected = mailMessages.find((m) => m.id === mailSelectedId) ?? null

  // Which account a sync failure is about, when we can say. An error names a
  // reason and never a way out of it, and the settings that caused it are the
  // ones you cannot reach — so the banner offers the account it can identify,
  // and stays silent rather than guessing between several.
  const failing =
    mailAccounts.find((a) => a.last_error) ??
    (mailAccounts.length === 1 ? mailAccounts[0] : undefined)
  // An empty list is about the account you are looking at. Naming whichever
  // account failed first blamed a healthy mailbox's silence on another one.
  const emptyFor =
    mailQuery.account_id == null
      ? failing
      : mailAccounts.find((a) => a.id === mailQuery.account_id)

  return (
    <div className="flex h-full">
      {/* ---- thread list ---- */}
      <section className="flex w-[400px] shrink-0 flex-col border-r border-line bg-page">
        <MailPaneSwitch />
        <div className="ds-toolbar border-b border-line px-2.5 py-2" data-density="compact" aria-label="Mail search toolbar">
          <div className="flex flex-1 items-center gap-1.5 rounded border border-line2 bg-page px-2 py-1">
            <Icon name="search" size={12} className="text-faint" />
            <input
              className="w-full bg-transparent text-[11.5px] text-ink outline-none placeholder:text-faint"
              placeholder="Search mail, people, attachments"
              value={mailQuery.search}
              onChange={(e) => void setMailQuery({ search: e.target.value })}
            />
          </div>
          <button
            className="btn-ghost ds-button" data-density="compact"
            title="Fetch new mail"
            disabled={mailSyncing}
            onClick={() => void syncMail()}
          >
            <Icon name="update" size={12} spin={mailSyncing} />
          </button>
        </div>

        <MailSyncStatus />

        <div className="flex items-center gap-1.5 border-b border-line px-2.5 py-1.5">
          <FilterTabs label="Mail filters" value={mailQuery.chip} onChange={chip=>void setMailQuery({chip})} options={CHIPS.map(c=>({id:c.key,label:c.label,icon:({all:'inbox',unread:'mail',flagged:'star',files:'attachment'} as const)[c.key]}))}/>
          <span className="ml-auto font-mono text-[9.5px] text-faint">{mailMessages.length}</span>
        </div>

        <div className="min-h-0 flex-1 overflow-auto p-1.5">
          {/* A failed sync must never look like an empty inbox. */}
          {mailError && (
            <div className="mb-2 rounded-lg border border-red-500/30 bg-red-500/5 px-3 py-2 text-[11.5px] leading-[1.55] text-err">
              <div className="flex items-start gap-2">
                <div className="min-w-0 flex-1">{mailError}</div>
                {/* A failure you have read and cannot put down stops being a
                    warning and becomes furniture. Dismissing forgets this
                    message, not the fault: the account row keeps its own red
                    dot and its own reason. */}
                <button
                  className="-mr-1 -mt-0.5 shrink-0 rounded p-1 text-err/70 hover:bg-red-500/10 hover:text-err"
                  title="Dismiss"
                  onClick={() => clearMailError()}
                >
                  <Icon name="close" size={12} />
                </button>
              </div>
              {failing && (
                <button
                  className="mt-1.5 inline-flex items-center gap-1 rounded border border-red-500/40 px-2 py-0.5 text-[11px] hover:bg-red-500/10"
                  onClick={() => openMailAccountEditor(failing.id)}
                >
                  <Icon name="settings" size={11} /> Fix {failing.address}
                </button>
              )}
            </div>
          )}
          {mailMessages.length === 0 && !mailError && (
            <div className="px-3 py-8 text-center text-[12px] leading-5 text-muted">
              {mailAccounts.length === 0 ? (
                <>
                  No mail accounts yet.
                  <br />
                  <button
                    className="mt-2 text-accent hover:text-ink"
                    onClick={() => openMailAccountEditor(0)}
                  >
                    Add one
                  </button>{' '}
                  to start fetching.
                </>
              ) : mailLoading ? (
                <>Loading mail…</>
              ) : emptyFor?.last_error ? (
                <>
                  Nothing fetched — {emptyFor.address} could not sync.
                  <br />
                  <button
                    className="mt-2 text-accent hover:text-ink"
                    onClick={() => openMailAccountEditor(emptyFor.id)}
                  >
                    Check its settings
                  </button>
                </>
              ) : (
                <>
                  {mailSyncing
                    ? 'Nothing here yet. A sync is still running.'
                    : 'Nothing here. Sync, or widen the filters.'}
                </>
              )}
            </div>
          )}
          {mailMessages.map((m) => (
            <ThreadCard
              key={m.id}
              msg={m}
              now={now}
              active={m.id === mailSelectedId}
              onClick={() => void selectMailMessage(m.id)}
              onFlag={() => void toggleMailFlag(m.id)}
            />
          ))}
        </div>
      </section>

      {/* ---- reader ---- */}
      <section className="flex min-w-0 flex-1 flex-col bg-page">
        {!selected ? (
          <div className="flex h-full items-center justify-center text-[12.5px] text-muted">
            Pick a message to read it.
          </div>
        ) : (
          <>
            <div className="border-b border-line px-5 py-3.5">
              <div className="flex items-start gap-2.5">
                <div className="min-w-0 flex-1">
                  <div className="text-[15px] font-semibold leading-[1.35] text-ink">
                    {selected.subject || '(no subject)'}
                  </div>
                  <div className="mt-1.5 flex flex-wrap items-center gap-2">
                    <Avatar msg={selected} size={22} />
                    <span className="text-[12.5px] text-body">
                      {selected.from_name || selected.from_addr}
                    </span>
                    <span className="font-mono text-[10.5px] text-muted">
                      &lt;{selected.from_addr}&gt;
                    </span>
                    {selected.is_bot && (
                      <span className="inline-flex items-center gap-1 rounded-full border border-violet-500/30 px-1.5 py-[1px] font-mono text-[9.5px] text-viol">
                        <Icon name="bot" size={9} /> automated
                      </span>
                    )}
                  </div>
                  <div className="mt-1 font-mono text-[10.5px] text-faint">
                    to {selected.account_address} · {new Date(selected.ts).toLocaleString()}
                  </div>
                </div>
                <button
                  className={`shrink-0 ${selected.flagged ? 'text-warn' : 'text-faint hover:text-warn'}`}
                  title={selected.flagged ? 'Remove flag' : 'Flag this message'}
                  onClick={() => void toggleMailFlag(selected.id)}
                >
                  <Icon name="star" size={15} />
                </button>
              </div>
            </div>

            <div className="flex items-center gap-1.5 border-b border-line px-5 py-1.5">
              <button className="btn-primary inline-flex items-center gap-1.5 text-[12px]" onClick={replyToSelected}>
                <Icon name="reply" size={12} /> Reply
              </button>
              <button
                className="btn-ghost px-1.5 py-1"
                title="Archive"
                onClick={() => void archiveMailMessage(selected.id)}
              >
                <Icon name="stash" size={12} />
              </button>
              <button
                className="btn-ghost px-1.5 py-1"
                title="Delete from this machine"
                onClick={() => void deleteMailMessage(selected.id)}
              >
                <Icon name="delete" size={12} />
              </button>
            </div>

            <Tabs
              tab={tab}
              setTab={setTab}
              files={mailBody?.attachments.length ?? selected.attachments}
              notes={mailNotes.length}
            />

            <div
              className={`min-h-0 flex-1 px-5 py-4 ${
                // The HTML body scrolls inside its own frame, so the pane must
                // not scroll too. Every other tab is ordinary content and does.
                tab === 'message' && mailBody?.body_html
                  ? 'flex flex-col overflow-hidden'
                  : 'overflow-auto'
              }`}
            >
              {!mailBody ? (
                <div className="font-mono text-[11px] text-muted">loading…</div>
              ) : tab === 'message' ? (
                mailBody.body_html ? (
                  <>
                    <HtmlBody key={mailBody.body_html} html={mailBody.body_html} />
                    <div className="mt-1.5 shrink-0 text-[11px] text-muted">
                      Remote images are blocked — a tracking pixel is a read receipt you did not
                      agree to.
                    </div>
                  </>
                ) : (
                  <pre className="whitespace-pre-wrap break-words font-sans text-[13px] leading-[1.7] text-body">
                    {mailBody.body_text || '(this message has no body)'}
                  </pre>
                )
              ) : tab === 'files' ? (
                mailBody.attachments.length === 0 ? (
                  <div className="text-[12px] text-muted">No attachments on this message.</div>
                ) : (
                  <div className="space-y-2">
                    {mailBody.attachments.map((f) => (
                      <div
                        key={f.id}
                        className="flex items-center gap-3 rounded-lg border border-line bg-panel px-3.5 py-2.5"
                      >
                        <Icon name="attachment" size={16} className="shrink-0 text-dim" />
                        <div className="min-w-0 flex-1">
                          <div className="truncate text-[12.5px] text-ink">{f.filename}</div>
                          <div className="font-mono text-[10px] text-muted">
                            {fmtBytes(f.bytes)} · {f.mime || 'unknown type'}
                          </div>
                        </div>
                        <span className="font-mono text-[9.5px] text-faint">
                          {f.file_path ? 'saved' : 'on the server'}
                        </span>
                      </div>
                    ))}
                    <div className="rounded-lg border border-line bg-panel px-3.5 py-2.5 text-[12px] leading-[1.6] text-muted">
                      Attachments stay in the message store until you save one — syncing a mailbox
                      must not quietly fill your disk.
                    </div>
                  </div>
                )
              ) : tab === 'source' ? (
                <pre className="whitespace-pre-wrap break-all rounded-lg border border-line bg-panel p-3.5 font-mono text-[11.5px] leading-[1.65] text-dim">
                  {mailBody.raw_headers || '(no headers stored)'}
                </pre>
              ) : (
                <AssistantPane />
              )}
            </div>
          </>
        )}
      </section>
    </div>
  )
}
