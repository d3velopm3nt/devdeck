import { useEffect, useState } from 'react'
import type { PluginPageState } from './registry'
import { plugins } from './runtime'

interface Props {
  page: PluginPageState
  busy: boolean
  menuError?: string
  run(action: () => Promise<unknown>): Promise<void>
}

export function PluginMenuControls({ page, busy, menuError, run }: Props) {
  const [order, setOrder] = useState(String(page.menu.order))
  useEffect(() => { setOrder(String(page.menu.order)) }, [page.menu.order])
  const field = 'rounded border border-line bg-page px-2 py-1.5 text-[12px] text-ink'
  return <div className="space-y-3">
    <div className="flex flex-wrap items-center justify-between gap-2">
      <span className="text-[12px] font-medium text-ink">{page.title}</span>
      <label className="flex items-center gap-2 text-[12px] text-body">
        <input type="checkbox" aria-label={`Show ${page.title} in menu`} checked={page.menu.visible} disabled={busy}
          onChange={event => { const visible = event.target.checked; void run(() => plugins.setPageMenu(page.id, { visible })) }} />Show in menu
      </label>
    </div>
    <div className="flex flex-wrap items-end gap-3">
      <label className="flex flex-col gap-1 text-[12px] text-dim">Section
        <select aria-label={`Menu section for ${page.title}`} value={page.menu.group} disabled={busy} className={field}
          onChange={event => { const group = event.target.value as typeof page.menu.group; void run(() => plugins.setPageMenu(page.id, { group })) }}>
          <option value="primary">Main</option><option value="shared">Shared</option><option value="tools">Tools</option>
        </select>
      </label>
      <form className="flex items-end gap-2" onSubmit={event => {
        event.preventDefault()
        if (order.trim()) void run(() => plugins.setPageMenu(page.id, { order: Number(order) }))
      }}>
        <label className="flex flex-col gap-1 text-[12px] text-dim">Order
          <input type="number" required min={-10000} max={10000} step={1} aria-label={`Menu order for ${page.title}`} className={`${field} w-24`} disabled={busy}
            value={order} onChange={event => setOrder(event.target.value)} />
        </label>
        <button type="submit" aria-label={`Save order for ${page.title}`} className="btn-ghost text-[12px]" disabled={busy || order === String(page.menu.order)}>Save order</button>
      </form>
      <button type="button" aria-label={`Reset menu for ${page.title}`} className="btn-ghost text-[12px]" disabled={busy || (!page.menuCustomized && !menuError)}
        onClick={() => { void run(async () => { await plugins.resetPageMenu(page.id); setOrder(String(page.order ?? 100)) }) }}>Reset to defaults</button>
    </div>
    <p className="text-[11px] text-muted">Lower numbers appear first within the section.</p>
  </div>
}
