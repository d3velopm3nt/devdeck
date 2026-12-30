import type { ComponentType } from 'react'
import type { IconName } from '../lib/icons'
import type { UsageReport } from '../lib/ipc'
import { BUILTIN_FEATURES, type BuiltinFeatureRoute } from './catalogue'

export type { UsageReport, UsageRow } from '../lib/ipc'
export type { BuiltinFeatureRoute } from './catalogue'
export type PluginDestination = `plugin:${string}/${string}`
export type PluginCapability = 'usage.read'
export const PLUGIN_API_VERSION = 1

/** Bundled code is trusted. These host checks are not a JavaScript sandbox. */
export interface PluginManifest {
  id: string
  name: string
  description: string
  version: string
  apiVersion: number
  runtime: 'bundled' | 'external'
  capabilities: readonly PluginCapability[]
  requires?: readonly string[]
}

export interface PluginHost {
  readonly signal: AbortSignal
  usage: { read(days: number): Promise<UsageReport> }
  /** Only this plugin's registered pages can be opened. */
  openPage(id: string): void
  /** Browser-local UI preferences only; never credentials or space knowledge. */
  preferences: { get(key: string): string | null; set(key: string, value: string): void }
}

export interface PluginViewProps { host: PluginHost }
export interface PluginPage {
  id: string
  title: string
  icon: IconName
  group: 'primary' | 'shared' | 'tools'
  /** Bundled compatibility route, declared in the owning definition. */
  route?: BuiltinFeatureRoute
  defaultVisible?: boolean
  sidebar?: ComponentType<PluginViewProps>
  sidebarWidth?: number
  /** Preserve document sessions while navigating to another feature. */
  keepAlive?: boolean
  /** Lower values appear first within the group. Defaults to 100. */
  order?: number
  component: ComponentType<PluginViewProps>
}
export interface PluginSettings {
  id: string
  title: string
  component: ComponentType<PluginViewProps>
}
export interface PluginCommand {
  id: string
  title: string
  run(host: PluginHost): void | Promise<void>
}
export interface PluginContributions {
  pages?: readonly PluginPage[]
  settings?: readonly PluginSettings[]
  commands?: readonly PluginCommand[]
  overlays?: readonly { id: string; title: string; component: ComponentType<PluginViewProps> }[]
}
export interface PluginContext {
  host: PluginHost
  /** Collected transactionally: nothing is visible until activation succeeds. */
  contribute(contributions: PluginContributions): void
  /** Synchronous teardown for bundled registrations/subscriptions. */
  onDispose(dispose: () => void): void
}
export interface PluginDefinition {
  manifest: PluginManifest
  /** Host-created descriptor for packages stored by the desktop installer. */
  external?: {
    enabled: boolean
    digest: string
    source: string
    previousVersion?: string | null
    persist(enabled: boolean): Promise<void>
  }
  /** Native enablement is durable and authoritative for these bundled plugins. */
  native?: boolean
  routes?: readonly BuiltinFeatureRoute[]
  /** Flush feature-owned UI state before disablement; rejection keeps the feature active. */
  beforeDisable?(host: PluginHost): void | Promise<void>
  activate(context: PluginContext): void | Promise<void>
}

export function pluginDestination(pageId: string): PluginDestination {
  const destination = `plugin:${pageId}`
  if (!isPluginDestination(destination)) throw Error(`Invalid plugin page ID: ${pageId}`)
  return destination
}

export function isPluginDestination(value: string): value is PluginDestination {
  return /^plugin:[a-z][a-z0-9-]*(?:\.[a-z][a-z0-9-]*)+\/[a-z][a-z0-9-]*$/.test(value)
}

/** Compatibility for destinations persisted before Analytics was a plugin. */
export function migratePluginDestination(value: string): string {
  if (value === 'analytics') return 'plugin:devdeck.analytics/overview'
  return BUILTIN_FEATURES.find(feature => value === `plugin:${feature.id}/overview`)?.route ?? value
}

export function pageDestination(page: Pick<PluginPage, 'id' | 'route'>): BuiltinFeatureRoute | PluginDestination {
  return page.route ?? pluginDestination(page.id)
}
