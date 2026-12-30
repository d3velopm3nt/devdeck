import { useState } from 'react'
import { open } from '@tauri-apps/plugin-dialog'
import { externalPackages, type ExternalPackage } from './external'
import { plugins } from './runtime'

export function ExternalPluginInstaller() {
  const [path, setPath] = useState('')
  const [review, setReview] = useState<ExternalPackage>()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [notice, setNotice] = useState('')
  const run = async (action: () => Promise<void>) => {
    setBusy(true); setError(''); setNotice('')
    try { await action() } catch (cause) { setError(String(cause)) }
    finally { setBusy(false) }
  }
  return <section aria-label="External plugin installation" className="space-y-3 rounded-xl border border-line bg-panel p-4">
    <h3 className="text-[14px] font-semibold text-ink">Install external plugin</h3>
    <p className="text-[12px] text-muted">Choose an unpacked DevDeck plugin folder containing devdeck-plugin.json. Review its capabilities before installing. New and updated packages start disabled.</p>
    <label className="flex flex-col gap-1 text-[12px] text-dim">Package folder
      <input aria-label="Plugin package folder" value={path} disabled={busy} onChange={event => { setPath(event.target.value); setReview(undefined); setNotice('') }} placeholder="Path to a plugin folder" className="rounded border border-line bg-page px-3 py-2 text-ink" />
    </label>
    <div className="flex gap-2">
      <button className="btn-ghost text-[12px]" disabled={busy} onClick={() => { void run(async () => {
        const selected = await open({ directory: true, multiple: false, title: 'Choose DevDeck plugin package' })
        if (typeof selected === 'string') { setPath(selected); setReview(undefined) }
      }) }}>Browse folders</button>
      <button className="btn-ghost text-[12px]" disabled={busy || !path.trim()} onClick={() => { void run(async () => { setReview(undefined); setReview(await externalPackages.inspect(path.trim())) }) }}>Review package</button>
    </div>
    {review && <div role="region" className="space-y-2 border-t border-line pt-3 text-[12px]" aria-label="Plugin package review">
      <p className="font-semibold text-ink">{review.manifest.name} · {review.manifest.version}</p>
      <p className="text-dim">{review.manifest.description}</p>
      <p className="text-muted">{review.manifest.id} · Local package · Signature not verified</p>
      <p className="text-muted">Requested capabilities: {review.manifest.capabilities.join(', ') || 'None'}</p>
      <p className="text-muted">{review.manifest.pages.length} pages · {review.manifest.settings.length} settings pages · {review.manifest.commands.length} commands{review.manifest.background ? ' · Background worker' : ''}</p>
      {!!review.manifest.requires?.length && <p className="text-muted">Requires: {review.manifest.requires.join(', ')}</p>}
      <p className="text-muted">Pages run in isolated frames. The host API provides scoped preferences, declared page navigation and optional usage reads. Install packages from authors you trust.</p>
      <button className="btn-primary text-[12px]" disabled={busy} onClick={() => { void run(async () => {
        const installed = await externalPackages.install(path.trim(), review.digest)
        await plugins.refreshExternal()
        setReview(undefined); setPath(''); setNotice(`${installed.manifest.name} ${installed.manifest.version} installed. Enable it below when ready.`)
      }) }}>Install reviewed package</button>
    </div>}
    {busy && <p role="status" className="text-[12px] text-muted">Working…</p>}
    {notice && <p role="status" className="text-[12px] text-ok">{notice}</p>}
    {error && <p role="alert" className="text-[12px] text-err">{error}</p>}
  </section>
}
