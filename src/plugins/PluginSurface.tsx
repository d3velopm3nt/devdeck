import { Component, Suspense, type ComponentType, type ReactNode } from 'react'
import { useApp } from '../store'
import { plugins, usePlugins } from './runtime'
import type { PluginSettings, PluginViewProps } from './sdk'

const matches = (page: { id: string; route?: string }, destination: string) => page.route === destination || `plugin:${page.id}` === destination

function ManagePlugins() {
  return <button className="btn-ghost text-[12px]" onClick={() => {
    useApp.getState().setSettingsTab('plugins')
    useApp.getState().setRailView('settings')
  }}>Manage plugins</button>
}

class PluginBoundary extends Component<{ pluginId: string; children: ReactNode }, { error: string }> {
  state = { error: '' }
  static getDerivedStateFromError(error: Error) { return { error: error.message } }
  componentDidCatch(error: Error) { plugins.fail(this.props.pluginId, error) }
  render() {
    return this.state.error ? <div role="alert" className="p-5 text-[12px] text-err">Plugin failed: {this.state.error}<ManagePlugins /></div> : this.props.children
  }
}

export function PluginUnavailable({ pluginId }: { pluginId?: string }) {
  const snapshot = usePlugins()
  const state = snapshot.plugins.find(p => p.manifest.id === pluginId)
  return <div className="flex h-full flex-col items-start gap-3 bg-page p-6 text-body">
      <h2 className="text-[15px] font-semibold text-ink">{state?.status === 'starting' ? 'Starting plugin…' : 'Plugin page unavailable'}</h2>
      <p role={state?.error ? 'alert' : 'status'} className="text-[12px] text-muted">{state?.error ?? (state?.status === 'ready' ? 'This plugin does not provide the saved page.' : state ? `${state.manifest.name} is ${state.status}.` : 'The plugin for this saved destination is not installed.')}</p>
      <ManagePlugins />
    </div>
}

function PluginView({ pluginId, view: View }: { pluginId: string; view: ComponentType<PluginViewProps> }) {
  return <PluginBoundary pluginId={pluginId}><Suspense fallback={<p role="status" className="p-5 text-[12px] text-muted">Loading feature…</p>}>
    <View host={plugins.host(pluginId)} />
  </Suspense></PluginBoundary>
}

export function PluginSurface({ destination }: { destination: string }) {
  const snapshot = usePlugins()
  const page = snapshot.pages.find(p => matches(p, destination))
  if (!page) return <PluginUnavailable pluginId={plugins.ownerForDestination(destination)} />
  return page.keepAlive ? null : <PluginView key={page.id} pluginId={page.pluginId} view={page.component} />
}

export function PluginSidebar({ destination }: { destination: string }) {
  const snapshot = usePlugins()
  const page = snapshot.pages.find(p => matches(p, destination))
  if (!page?.sidebar) return null
  const content = <PluginView key={`${page.id}/sidebar`} pluginId={page.pluginId} view={page.sidebar} />
  return page.sidebarWidth ? <aside style={{ width: page.sidebarWidth }} className="shrink-0 overflow-hidden border-r border-line">{content}</aside> : content
}

export function PluginPersistentPages({ destination }: { destination: string }) {
  const snapshot = usePlugins()
  return <>{snapshot.pages.filter(page => page.keepAlive).map(page => <div key={page.id} className={matches(page, destination) ? 'h-full' : 'hidden'}>
    <PluginView pluginId={page.pluginId} view={page.component} />
  </div>)}</>
}

export function PluginOverlays() {
  const snapshot = usePlugins()
  return <>{snapshot.overlays.map(overlay => <PluginView key={overlay.id} pluginId={overlay.pluginId} view={overlay.component} />)}</>
}

/** Guard cross-feature document views without closing or rewriting saved tabs. */
export function FeatureGate({ pluginId, children }: { pluginId: string; children: ReactNode }) {
  const snapshot = usePlugins()
  return snapshot.plugins.some(plugin => plugin.manifest.id === pluginId && plugin.status === 'ready')
    ? <PluginBoundary pluginId={pluginId}>{children}</PluginBoundary> : <PluginUnavailable pluginId={pluginId} />
}

export function PluginSettingsSurface({ contribution, pluginId }: { contribution: PluginSettings; pluginId: string }) {
  const View = contribution.component
  return <PluginBoundary key={pluginId} pluginId={pluginId}><Suspense fallback={<p className="text-[12px] text-muted">Loading settings…</p>}>
    <View host={plugins.host(pluginId)} />
  </Suspense></PluginBoundary>
}
