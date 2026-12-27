import { invoke } from '@tauri-apps/api/core'
import { useRef, useState } from 'react'

type Check = {
  ok: boolean
  elapsedMs: number
  steps: { name: string; ok: boolean; detail: string }[]
}
type Entry = Check & { at: number }
const sessionHistory = new Map<number, Entry[]>()
const sessionLastSuccess = new Map<number, number>()

export function MailMcpDiagnostics({ accountId }: { accountId: number }) {
  const [history, setHistory] = useState(() => sessionHistory.get(accountId) ?? [])
  const [busy, setBusy] = useState(false)
  const running = useRef(false)
  const lastSuccess = sessionLastSuccess.get(accountId)
  const latest = history[0]
  async function run() {
    if (running.current) return
    running.current = true
    setBusy(true)
    const started = performance.now()
    let result: Check
    try {
      result = await invoke<Check>('mail_mcp_diagnostics', { accountId })
    } catch {
      result = { ok: false, elapsedMs: Math.round(performance.now() - started), steps: [{ name: 'Start', ok: false, detail: 'The local check could not run. Make sure this is the DevDeck desktop app and the mailbox still exists.' }] }
    }
    const entries = [{ ...result, at: Date.now() }, ...(sessionHistory.get(accountId) ?? [])].slice(0, 8)
    sessionHistory.set(accountId, entries)
    if (result.ok) sessionLastSuccess.set(accountId, entries[0].at)
    setHistory(entries)
    setBusy(false)
    running.current = false
  }

  return <div className="mt-3 border-t border-line pt-3">
    <p className="text-xs text-muted" role="status">Last successful MCP check: {lastSuccess ? new Date(lastSuccess).toLocaleString() : 'Not checked this session'}
      {latest && !latest.ok ? ' · Latest check failed' : ''}
    </p>
    <details className="mt-2 text-xs">
      <summary className="cursor-pointer font-medium text-ink">MCP diagnostics</summary>
      <p className="mt-2 text-muted">Starts the read-only connector on demand and stops it after the check. No emails are opened.</p>
      <button type="button" className="btn-ghost mt-2" disabled={busy} onClick={() => void run()}>{busy ? 'Testing…' : 'Test connection'}</button>
      <p className="mt-2 text-muted">Local diagnostics log · this session only</p>
      {history.length === 0 ? <p className="mt-1 text-muted">No checks yet.</p> : <ol className="mt-2 space-y-2" aria-label="Mail MCP diagnostics log">
        {history.map((entry, i) => <li key={entry.at + ':' + i}>
          <span className={entry.ok ? 'text-ink' : 'text-warn'}>{entry.ok ? 'Passed' : 'Failed'} · {entry.elapsedMs} ms · {new Date(entry.at).toLocaleTimeString()}</span>
          <ul className="mt-1 space-y-1 text-muted">{entry.steps.map(step => <li key={step.name}><code>{step.name}</code>: {step.detail}</li>)}</ul>
        </li>)}
      </ol>}
    </details>
  </div>
}

