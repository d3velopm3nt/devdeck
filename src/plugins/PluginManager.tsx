import { useState } from 'react'
import { PageHeader } from '../components/ui/DesignSystem'
import { plugins, usePlugins } from './runtime'
import { PluginSettingsSurface } from './PluginSurface'
import { PluginMenuControls } from './PluginMenuControls'
import { nativeDefinitions } from './native'
import { ExternalPluginInstaller } from './ExternalPluginInstaller'
import { externalPackages } from './external'

export function PluginManager() {
  const snapshot = usePlugins()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [query, setQuery] = useState('')
  const matches = snapshot.plugins.filter(plugin => `${plugin.manifest.name} ${plugin.manifest.id} ${plugin.manifest.description}`.toLowerCase().includes(query.trim().toLowerCase()))
  const run = async (action: () => Promise<unknown>) => {
    setBusy(true); setError('')
    try { await action() } catch (cause) { setError(String(cause)) }
    finally { setBusy(false) }
  }
  return <div className="plugin-manager h-full overflow-auto text-body">
    <div className="plugin-manager-inner">
      <PageHeader title="Plugins" description="Enable features, arrange their menu entries, and manage preferences." />
      <p className="max-w-3xl text-[12px] text-muted">Manage bundled features and installed external plugins. Menu visibility is independent of enablement.</p>
      <p className="max-w-3xl text-[12px] text-muted">Disabling a plugin stops its background services and closes its pages. Terminal sessions, managed services and worker runs owned by it are stopped. In-flight requests and package installers finish or cancel before the plugin reports stopped. Settings, audit logging and approval handling remain available.</p>
      <div className="plugin-manager-layout">
      <div className="plugin-management-list">
      <label className="plugin-search flex flex-col gap-1 text-[12px] text-dim">Find plugins
        <input aria-label="Find plugins" type="search" value={query} onChange={event => setQuery(event.target.value)} className="rounded border border-line bg-panel px-3 py-2 text-ink" placeholder="Search by name or feature" />
      </label>
      {error && <p role="alert" className="text-[12px] text-err">{error}</p>}
      {snapshot.menuError && <p role="alert" className="text-[12px] text-warn">{snapshot.menuError}</p>}
      {snapshot.nativeError && <p role="alert" className="text-[12px] text-err">{snapshot.nativeError}</p>}
      {snapshot.externalError && <p role="alert" className="text-[12px] text-err">{snapshot.externalError}</p>}
      {snapshot.externalBroken?.map(item => <div key={item.id} role="alert" className="space-y-2 text-[12px] text-err">
        <p>{item.id}: {item.error}</p>
        <button className="btn-ghost" disabled={busy} onClick={() => { void run(async () => { await externalPackages.uninstall(item.id); await plugins.refreshExternal() }) }}>Remove broken package {item.id}</button>
      </div>)}
      {!matches.length && <p className="text-[12px] text-muted">No matching plugins.</p>}
      <div className="plugin-cards">
      {matches.map(state => {
        const id = state.manifest.id
        const blockers = snapshot.plugins.filter(p => p.enabled && p.manifest.requires?.includes(id))
        return <section key={id} aria-label={`${state.manifest.name} plugin`} className="plugin-review-card min-w-0 rounded-xl border border-line bg-panel">
          <div className="plugin-card-header flex items-center justify-between gap-4">
            <div><h3 className="text-[14px] font-semibold text-ink">{state.manifest.name}</h3><p className="text-[11px] text-muted">Version {state.manifest.version} · {state.external ? 'External' : 'Bundled'}</p></div>
            <label className="flex shrink-0 items-center gap-2 text-[12px]">
              <input type="checkbox" aria-label={`Enable ${state.manifest.name}`} checked={state.enabled} disabled={busy || (state.enabled && blockers.length > 0)}
                onChange={event => { void run(() => plugins.setEnabled(id, event.target.checked)) }} />Enabled
            </label>
          </div>
          <p className="plugin-description text-[12px] text-dim">{state.manifest.description}</p>
          <div className="plugin-card-columns">
          <div className="plugin-overview space-y-2">
          <p role="status" className="text-[12px] text-muted">Status: {state.status}</p>
          {state.native && <div className="space-y-1 text-[11px] text-muted" aria-label={`${state.manifest.name} background services`}>
            <p>Native services: {state.native.status} · {state.native.active} active tasks</p>
            <p>{nativeDefinitions.find(definition => definition.id === id)?.services.join(', ') || 'No independent background services.'}</p>
            {state.native.status === 'stopping' && <p role="status" className="text-warn">Waiting for in-flight work and cleanup to finish. No new work can start.</p>}
            {state.native.status === 'stopping' && <button className="btn-ghost text-[12px]" disabled={busy} onClick={() => { void run(() => plugins.setEnabled(id, false)) }}>Retry stopping {state.manifest.name}</button>}
            {state.native.error && <p role="alert" className="text-err">{state.native.error}</p>}
          </div>}
          {state.error && <p role="alert" className="text-[12px] text-err">{state.error}</p>}
          {state.external && <div className="space-y-2 text-[11px] text-muted">
            <p className="break-all">Installed from {state.external.source}</p>
            <p>Update by reviewing a new version above while this plugin is disabled. Uninstall keeps preferences and menu choices.</p>
            <div className="flex gap-2">
              {!!state.external.previousVersion && <button className="btn-ghost text-[12px]" disabled={busy || state.enabled} onClick={() => { void run(async () => { await externalPackages.rollback(id); await plugins.refreshExternal() }) }}>Restore version {state.external.previousVersion}</button>}
              <button className="btn-ghost text-[12px]" disabled={busy || state.enabled || blockers.length > 0} onClick={() => { void run(async () => { await externalPackages.uninstall(id); await plugins.refreshExternal() }) }}>Uninstall {state.manifest.name}</button>
            </div>
          </div>}
          <p className="text-[11px] text-muted">Capabilities: {state.manifest.capabilities.join(', ') || 'None'}</p>
          {!!state.manifest.requires?.length && <p className="text-[11px] text-muted">Requires: {state.manifest.requires.join(', ')}</p>}
          {blockers.length > 0 && <p className="text-[11px] text-muted">Required by: {blockers.map(p => p.manifest.name).join(', ')}</p>}
          {state.status === 'failed' && <button className="btn-ghost text-[12px]" disabled={busy} onClick={() => { void run(() => plugins.setEnabled(id, true)) }}>Retry {state.manifest.name}</button>}
          {snapshot.commands.filter(command => command.pluginId === id).map(command => <button key={command.id} className="btn-ghost text-[12px]" disabled={busy}
            onClick={() => { void run(() => plugins.executeCommand(command.id)) }}>{command.title}</button>)}
          </div>
          <div className="plugin-configuration space-y-3">
          <div className="space-y-3">
            <h4 className="text-[12px] font-semibold text-ink">Menu</h4>
            <p className="text-[11px] text-muted">Hiding a menu entry keeps the plugin enabled. Disabling keeps saved data and menu preferences.</p>
            {snapshot.pages.filter(page => page.pluginId === id).map(page => <PluginMenuControls key={page.id} page={page} busy={busy} menuError={snapshot.menuError} run={run} />)}
            {state.status !== 'ready' && <p className="text-[11px] text-muted">Enable this plugin and resolve any errors to edit its menu entries.</p>}
            {state.status === 'ready' && !snapshot.pages.some(page => page.pluginId === id) && <p className="text-[11px] text-muted">This plugin has no menu entries.</p>}
          </div>
          {snapshot.settings.filter(settings => settings.pluginId === id).map(settings => <div key={settings.id} className="space-y-3 border-t border-line pt-3">
            <h4 className="text-[12px] font-semibold text-ink">{settings.title}</h4>
            <PluginSettingsSurface contribution={settings} pluginId={id} />
          </div>)}
          </div>
          </div>
        </section>
      })}
      </div>
      </div>
      <aside className="plugin-install-column"><ExternalPluginInstaller /></aside>
      </div>
    </div>
  </div>
}
