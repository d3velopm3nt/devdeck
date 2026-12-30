import {
  PLUGIN_API_VERSION, pageDestination,
  type PluginDefinition, type PluginManifest, type PluginHost,
  type PluginContributions, type PluginPage, type PluginSettings, type PluginCommand,
} from './sdk.ts'
import { defaultMenu, PLUGIN_MENU_KEY, readMenuOverrides, validateMenu, type PluginMenuPreferences, type PluginMenuOverrides } from './menu.ts'
import { BUILTIN_FEATURES } from './catalogue'
import type { NativePluginState, NativePluginServices } from './native'

type Storage = Pick<globalThis.Storage, 'getItem' | 'setItem'>
type Status = 'disabled' | 'starting' | 'ready' | 'stopping' | 'failed'
export interface PluginState {
  manifest: PluginManifest
  enabled: boolean
  status: Status
  error?: string
  native?: NativePluginState
  external?: Pick<NonNullable<PluginDefinition['external']>, 'digest' | 'source' | 'previousVersion'>
}
type Owned<T> = T & { pluginId: string }
export type PluginPageState = Owned<PluginPage> & { menu: PluginMenuPreferences; menuCustomized: boolean }
export interface PluginSnapshot {
  plugins: readonly PluginState[]
  /** All available pages, including those hidden from navigation. */
  pages: readonly PluginPageState[]
  navigation: readonly Owned<PluginPage>[]
  menuError?: string
  nativeError?: string
  externalError?: string
  externalBroken?: readonly { id: string; error: string }[]
  settings: readonly Owned<PluginSettings>[]
  commands: readonly Owned<PluginCommand>[]
  overlays: readonly Owned<NonNullable<PluginContributions['overlays']>[number]>[]
}
interface Session {
  host: PluginHost
  controller: AbortController
  contributions: Required<PluginContributions>
  disposers: (() => void)[]
  closed: boolean
}
interface RecordEntry extends PluginState { definition: PluginDefinition; session?: Session; invalid?: string }
interface Services {
  usage: PluginHost['usage']
  native?: NativePluginServices
  external?: {
    load(): Promise<{ definitions: PluginDefinition[]; errors: string[]; broken?: { id: string; error: string }[] }>
    usageRead?(id: string, days: number): ReturnType<PluginHost['usage']['read']>
  }
  navigate(destination: ReturnType<typeof pageDestination>): void
}
const ENABLED_KEY = 'devdeck.plugins.enabled.v1'
const message = (error: unknown) => error instanceof Error ? error.message : String(error)

export function validateManifest(manifest: PluginManifest) {
  if (!/^[a-z][a-z0-9-]*(?:\.[a-z][a-z0-9-]*)+$/.test(manifest.id)) throw Error('Plugin ID must be namespaced, e.g. devdeck.analytics')
  if (!manifest.name?.trim() || !manifest.description?.trim()) throw Error('Plugin name and description are required')
  if (!/^\d+\.\d+\.\d+(?:-[\w.-]+)?$/.test(manifest.version)) throw Error('Invalid plugin version')
  if (manifest.apiVersion !== PLUGIN_API_VERSION) throw Error('Unsupported plugin API version')
  if (manifest.runtime !== 'bundled' && manifest.runtime !== 'external') throw Error('Unsupported plugin runtime')
  if (!Array.isArray(manifest.capabilities) || manifest.capabilities.some(c => c !== 'usage.read')) throw Error('Unknown plugin capability')
  if (new Set(manifest.capabilities).size !== manifest.capabilities.length) throw Error('Duplicate capability')
  if (manifest.requires && (!Array.isArray(manifest.requires) || manifest.requires.some(id => typeof id !== 'string'))) throw Error('Invalid plugin dependencies')
}

/** Bundled UI contributions coordinated with the native runtime where declared. */
export class PluginRegistry {
  private records: RecordEntry[]
  private listeners = new Set<() => void>()
  private snapshot: PluginSnapshot = { plugins: [], pages: [], navigation: [], settings: [], commands: [], overlays: [] }
  private menuOverrides: PluginMenuOverrides = Object.create(null)
  private menuError?: string
  private nativeError?: string
  private nativePollError?: string
  private externalError?: string
  private externalBroken: { id: string; error: string }[] = []
  private externalRefreshing?: Promise<void>
  private refreshing?: Promise<void>
  private queue: Promise<unknown> = Promise.resolve()
  private started?: Promise<void>
  private desired: Record<string, boolean> = Object.create(null)
  private services: Services
  private storage: Storage

  constructor(definitions: readonly PluginDefinition[], services: Services, storage: Storage) {
    this.services = services
    this.storage = storage
    try { this.menuOverrides = readMenuOverrides(storage.getItem(PLUGIN_MENU_KEY)) }
    catch (error) { this.menuError = `Could not read menu preferences. Using plugin defaults: ${message(error)}` }
    let storageError: string | undefined
    try {
      const saved: unknown = JSON.parse(storage.getItem(ENABLED_KEY) ?? '{}')
      if (!saved || typeof saved !== 'object' || Array.isArray(saved) || Object.values(saved).some(value => typeof value !== 'boolean')) throw Error('Invalid saved plugin enablement')
      for (const [id, enabled] of Object.entries(saved)) this.desired[id] = enabled as boolean
    } catch (error) { storageError = `Could not read plugin preferences: ${message(error)}` }
    this.records = definitions.map(definition => {
      let invalid: string | undefined
      try {
        validateManifest(definition.manifest)
        if (definition.manifest.runtime === 'external' && !definition.external) throw Error('External plugins must be loaded by the package installer')
        if (definitions.filter(d => d.manifest.id === definition.manifest.id).length > 1) throw Error('Duplicate plugin ID')
        for (const route of definition.routes ?? []) {
          if (!BUILTIN_FEATURES.some(feature => feature.route === route)) throw Error(`Unknown bundled route: ${route}`)
          if (definitions.filter(d => d.routes?.includes(route)).length > 1) throw Error(`Duplicate plugin route: ${route}`)
        }
      } catch (error) { invalid = message(error) }
      // Fail closed if saved enablement cannot be read; do not restart an opted-out feature.
      const enabled = !storageError && this.desired[definition.manifest.id] !== false
      return { definition, manifest: definition.manifest, enabled, invalid,
        status: invalid || storageError ? 'failed' : enabled ? 'starting' : 'disabled', error: invalid ?? storageError }
    })
    this.publish()
  }

  getSnapshot = () => this.snapshot
  subscribe = (listener: () => void) => { this.listeners.add(listener); return () => { this.listeners.delete(listener) } }

  private publish() {
    const ready = this.records.filter(r => r.status === 'ready' && r.session)
    const pages: PluginPageState[] = ready.flatMap(r => r.session!.contributions.pages.map(page => ({
      ...page, pluginId: r.manifest.id,
      menu: { ...(this.menuOverrides[page.id] ?? defaultMenu(page)) },
      menuCustomized: Object.hasOwn(this.menuOverrides, page.id),
    })))
    this.snapshot = {
      plugins: this.records.map(({ manifest, enabled, status, error, native, definition }) => ({ manifest, enabled, status, error, native,
        external: definition.external ? { digest: definition.external.digest, source: definition.external.source, previousVersion: definition.external.previousVersion } : undefined })),
      pages,
      navigation: pages.filter(page => page.menu.visible).map(page => ({ ...page, group: page.menu.group, order: page.menu.order })),
      menuError: this.menuError,
      nativeError: [this.nativeError, this.nativePollError].filter(Boolean).join('; ') || undefined,
      externalError: this.externalError,
      externalBroken: this.externalBroken,
      settings: ready.flatMap(r => r.session!.contributions.settings.map(s => ({ ...s, pluginId: r.manifest.id }))),
      commands: ready.flatMap(r => r.session!.contributions.commands.map(c => ({ ...c, pluginId: r.manifest.id }))),
      overlays: ready.flatMap(r => r.session!.contributions.overlays.map(c => ({ ...c, pluginId: r.manifest.id }))),
    }
    for (const listener of this.listeners) listener()
  }

  private enqueue<T>(work: () => Promise<T>): Promise<T> {
    const result = this.queue.then(work)
    this.queue = result.catch(() => {})
    return result
  }

  start(): Promise<void> {
    return this.started ??= this.enqueue(async () => {
      await this.loadExternal()
      const managed = this.records.filter(record => record.definition.native)
      if (managed.length) {
        try {
          if (!this.services.native) throw Error('Native plugin lifecycle service is unavailable')
          const boot = await this.services.native.bootstrap(Object.fromEntries(managed.map(record => [record.manifest.id, record.enabled])))
          this.nativeError = boot.error ?? undefined
          for (const record of managed) {
            const state = boot.states.find(state => state.id === record.manifest.id)
            if (!state) throw Error(`Missing native state for ${record.manifest.id}`)
            record.native = state
            record.enabled = state.enabled
            record.error = record.invalid ?? state.error ?? undefined
            record.status = record.error ? 'failed' : state.enabled ? 'starting' : state.status === 'stopping' ? 'stopping' : 'disabled'
          }
        } catch (error) {
          this.nativeError = `Native plugin startup failed: ${message(error)}`
          for (const record of managed) { record.enabled = false; record.status = 'failed'; record.error = this.nativeError }
        }
        this.publish()
      }
      for (const record of this.records) if (record.enabled) await this.activate(record, [])
    })
  }

  private async activate(record: RecordEntry, ancestors: string[]): Promise<void> {
    if (record.status === 'ready') return
    const id = record.manifest.id
    try {
      if (record.invalid) throw Error(record.invalid)
      if (!record.enabled) throw Error(`Dependency ${id} is disabled`)
      if (ancestors.includes(id)) throw Error(`Plugin dependency cycle: ${[...ancestors, id].join(' → ')}`)
      for (const dependency of record.manifest.requires ?? []) {
        const target = this.records.find(r => r.manifest.id === dependency)
        if (!target) throw Error(`Missing dependency: ${dependency}`)
        if (!target.enabled) throw Error(`Dependency ${dependency} is disabled`)
        await this.activate(target, [...ancestors, id])
        if (target.status !== 'ready') throw Error(`Dependency ${dependency} is unavailable: ${target.error ?? target.status}`)
      }
      record.status = 'starting'
      record.error = undefined
      this.publish()
      const controller = new AbortController()
      const contributions: Required<PluginContributions> = { pages: [], settings: [], commands: [], overlays: [] }
      const check = () => {
        if (controller.signal.aborted) throw Error('Plugin is no longer active')
      }
      const host: PluginHost = {
        signal: controller.signal,
        usage: { read: async days => {
          check()
          if (!record.manifest.capabilities.includes('usage.read')) throw Error('Missing capability: usage.read')
          if (!Number.isInteger(days) || days < 1 || days > 365) throw Error('Usage period must be between 1 and 365 days')
          let report
          if (record.definition.external) {
            if (!this.services.external?.usageRead) throw Error('External usage service is unavailable')
            report = await this.services.external.usageRead(id, days)
          } else report = await this.services.usage.read(days)
          check()
          return report
        } },
        openPage: pageId => {
          check()
          if (record.status !== 'ready' || !contributions.pages.some(p => p.id === pageId)) throw Error('Plugin page is unavailable')
          this.services.navigate(pageDestination(contributions.pages.find(page => page.id === pageId)!))
        },
        preferences: {
          get: key => {
            check()
            if (!record.definition.external) return this.storage.getItem(this.preferenceKey(id, key))
            this.preferenceKey(id, key)
            const saved = JSON.parse(this.storage.getItem(`devdeck.plugins.external-preferences.${id}`) ?? '{}')
            return Object.hasOwn(saved, key) && typeof saved[key] === 'string' ? saved[key] : null
          },
          set: (key, value) => {
            check()
            if (!record.definition.external) { this.storage.setItem(this.preferenceKey(id, key), value); return }
            this.preferenceKey(id, key)
            const storageKey = `devdeck.plugins.external-preferences.${id}`
            const saved = { ...JSON.parse(this.storage.getItem(storageKey) ?? '{}'), [key]: value }
            const raw = JSON.stringify(saved)
            if (Object.keys(saved).length > 128 || raw.length > 65536 || value.length > 8192) throw Error('Plugin preference quota exceeded')
            this.storage.setItem(storageKey, raw)
          },
        },
      }
      const session: Session = { host, controller, contributions, disposers: [], closed: false }
      record.session = session
      const ensureOpen = () => { check(); if (session.closed) throw Error('Plugin registration is closed') }
      // A stalled activation cannot hold up the rest of the bundled catalogue.
      let timer: ReturnType<typeof setTimeout> | undefined
      try {
        await Promise.race([
          Promise.resolve().then(() => record.definition.activate({
            host,
            contribute: added => {
              ensureOpen()
              const used = new Set([...contributions.pages, ...contributions.settings, ...contributions.commands, ...contributions.overlays].map(c => c.id))
              for (const contribution of [...added.pages ?? [], ...added.settings ?? [], ...added.commands ?? [], ...added.overlays ?? []]) {
                if (!contribution.id.startsWith(`${id}/`) || !/^[a-z][a-z0-9-]*$/.test(contribution.id.slice(id.length + 1))) throw Error(`Invalid contribution ID: ${contribution.id}`)
                if (used.has(contribution.id)) throw Error(`Duplicate contribution ID: ${contribution.id}`)
                if (!contribution.title?.trim()) throw Error('Contribution title is required')
                used.add(contribution.id)
              }
              for (const page of added.pages ?? []) {
                validateMenu(defaultMenu(page))
                if (page.route && !record.definition.routes?.includes(page.route)) throw Error('Page route was not declared by this plugin')
                if (page.route && [...contributions.pages, ...added.pages ?? []].filter(p => p.route === page.route).length > 1) throw Error('Duplicate page route')
                if (page.sidebarWidth !== undefined && (!Number.isInteger(page.sidebarWidth) || page.sidebarWidth < 180 || page.sidebarWidth > 400)) throw Error('Invalid sidebar width')
              }
              contributions.pages = [...contributions.pages, ...added.pages ?? []]
              contributions.settings = [...contributions.settings, ...added.settings ?? []]
              contributions.commands = [...contributions.commands, ...added.commands ?? []]
              contributions.overlays = [...contributions.overlays, ...added.overlays ?? []]
            },
            onDispose: dispose => { ensureOpen(); session.disposers.push(dispose) },
          })),
          new Promise<never>((_, reject) => { timer = setTimeout(() => reject(Error('Plugin activation timed out')), 10000) }),
        ])
      } finally { clearTimeout(timer); session.closed = true }
      if (record.definition.native) {
        if (!this.services.native) throw Error('Native plugin lifecycle service is unavailable')
        record.native = await this.services.native.setEnabled(id, true)
        if (!record.native.enabled || record.native.status !== 'running') throw Error('Native plugin could not start')
      }
      record.status = 'ready'
    } catch (error) {
      const cleanupError = this.dispose(record)
      if (record.definition.external) {
        try { await record.definition.external.persist(false); record.enabled = false }
        catch (stopError) { this.externalError = `Could not save failed plugin disablement: ${message(stopError)}` }
      }
      if (record.definition.native && this.services.native) {
        try { record.native = await this.services.native.setEnabled(id, false); record.enabled = record.native.enabled }
        catch (stopError) { this.nativeError = `Could not stop ${id} after activation failure: ${message(stopError)}` }
      }
      record.status = 'failed'
      record.error = [message(error), cleanupError].filter(Boolean).join('; ')
    }
    this.publish()
  }

  private preferenceKey(id: string, key: string) {
    if (!/^[a-z][a-z0-9.-]*$/.test(key)) throw Error('Invalid preference key')
    return `devdeck.plugins.preferences.${id}:${key}`
  }

  private dispose(record: RecordEntry): string | undefined {
    const session = record.session
    if (!session) return
    session.closed = true
    session.controller.abort()
    const errors: string[] = []
    for (const dispose of session.disposers.reverse()) {
      try { dispose() } catch (error) { errors.push(message(error)) }
    }
    record.session = undefined
    return errors.length ? `Cleanup failed: ${errors.join('; ')}` : undefined
  }

  setEnabled(id: string, enabled: boolean): Promise<void> {
    return this.enqueue(async () => {
      const record = this.records.find(r => r.manifest.id === id)
      if (!record) throw Error('Unknown plugin')
      if (!enabled) {
        const dependents = this.records.filter(r => r.enabled && r.manifest.requires?.includes(id))
        if (dependents.length) throw Error(`Required by: ${dependents.map(r => r.manifest.name).join(', ')}`)
      }
      if (enabled && record.invalid) throw Error(record.invalid)
      if (!enabled && record.status === 'ready' && record.session) await record.definition.beforeDisable?.(record.session.host)
      if (record.definition.external) {
        await record.definition.external.persist(enabled)
        record.enabled = enabled
        if (enabled) await this.activate(record, [])
        else {
          record.error = this.dispose(record)
          record.status = record.error ? 'failed' : 'disabled'
        }
        this.publish()
        return
      }
      if (record.definition.native) {
        if (!this.services.native) throw Error('Native plugin lifecycle service is unavailable')
        if (enabled) {
          if (record.native?.status === 'stopping') throw Error('Native work is still stopping. Wait before re-enabling this plugin.')
          record.enabled = true
          if (record.status !== 'ready') await this.activate(record, [])
          else {
            record.native = await this.services.native.setEnabled(id, true)
            record.enabled = record.native.enabled
          }
        } else {
          const native = await this.services.native.setEnabled(id, false)
          const cleanupError = this.dispose(record)
          record.native = native
          record.enabled = native.enabled
          record.error = cleanupError ?? native.error ?? undefined
          record.status = cleanupError ? 'failed' : native.status === 'stopping' ? 'stopping' : 'disabled'
        }
        if (!enabled || record.status === 'ready') this.nativeError = undefined
        this.desired = { ...this.desired, [id]: record.enabled }
        // Native SQLite state is authoritative. A failed browser mirror cannot
        // undo a stop or make an acknowledged native change appear rejected.
        try { this.storage.setItem(ENABLED_KEY, JSON.stringify(this.desired)) }
        catch (error) { this.nativeError = `Native change saved; browser preference mirror failed: ${message(error)}` }
        this.publish()
        return
      }
      const next = { ...this.desired, [id]: enabled }
      // Save first. A failed write must not appear to have changed enablement.
      this.storage.setItem(ENABLED_KEY, JSON.stringify(next))
      this.desired = next
      record.enabled = enabled
      if (enabled && record.status !== 'ready') await this.activate(record, [])
      else if (!enabled) {
        record.status = 'stopping'
        this.publish()
        record.error = this.dispose(record)
        record.status = record.error ? 'failed' : 'disabled'
      }
      this.publish()
    })
  }

  host(id: string): PluginHost {
    const record = this.records.find(r => r.manifest.id === id && r.status === 'ready')
    if (!record?.session) throw Error('Plugin is unavailable')
    return record.session.host
  }

  ownerForDestination(destination: string): string | undefined {
    if (destination.startsWith('plugin:')) return destination.slice(7).split('/')[0]
    return this.records.find(record => record.definition.routes?.some(route => route === destination))?.manifest.id
  }

  /** Serialized with enable/disable so a stale poll cannot overwrite a change. */
  refreshNative(): Promise<void> {
    if (!this.services.native) return Promise.resolve()
    return this.refreshing ??= this.enqueue(async () => {
      try {
        const states = await this.services.native!.status()
        let changed = !!this.nativePollError
        this.nativePollError = undefined
        for (const record of this.records.filter(record => record.definition.native)) {
          const state = states.find(state => state.id === record.manifest.id)
          if (!state) throw Error(`Missing native state for ${record.manifest.id}`)
          if (JSON.stringify(record.native) === JSON.stringify(state)) continue
          const wasEnabled = record.native?.enabled
          record.native = state
          changed = true
          if (!state.enabled) {
            const cleanupError = this.dispose(record)
            record.enabled = false
            if (record.status !== 'failed') {
              record.error = cleanupError ?? state.error ?? undefined
              record.status = cleanupError ? 'failed' : state.status === 'stopping' ? 'stopping' : 'disabled'
            }
          } else if (state.status === 'failed') {
            this.dispose(record)
            record.status = 'failed'
            record.enabled = true
            record.error = state.error ?? 'Native background worker failed'
          } else if (!wasEnabled) {
            record.enabled = true
            await this.activate(record, [])
          }
        }
        if (changed) this.publish()
      } catch (error) {
        this.nativePollError = `Cannot confirm native plugin status: ${message(error)}`
        this.publish()
      }
    }).finally(() => { this.refreshing = undefined })
  }

  private async loadExternal(activate = false): Promise<void> {
    if (!this.services.external) return
    try {
      const catalog = await this.services.external.load()
      const ids = new Set<string>()
      for (const definition of catalog.definitions) {
        validateManifest(definition.manifest)
        const id = definition.manifest.id
        if (!definition.external || definition.manifest.runtime !== 'external' || definition.native || definition.routes?.length || ids.has(id)
          || this.records.some(r => r.manifest.id === id && !r.definition.external)) throw Error(`Invalid or conflicting external plugin: ${id}`)
        ids.add(id)
      }
      let changed = this.externalError !== (catalog.errors.join('; ') || undefined)
      if (JSON.stringify(this.externalBroken) !== JSON.stringify(catalog.broken ?? [])) changed = true
      this.externalBroken = catalog.broken ?? []
      this.externalError = catalog.errors.join('; ') || undefined
      for (const record of [...this.records]) {
        if (!record.definition.external) continue
        const incoming = catalog.definitions.find(d => d.manifest.id === record.manifest.id)
        if (!incoming || incoming.external!.digest !== record.definition.external.digest) {
          this.dispose(record)
          this.records.splice(this.records.indexOf(record), 1)
          changed = true
        }
      }
      for (const definition of catalog.definitions) {
        let record = this.records.find(r => r.manifest.id === definition.manifest.id)
        const enabled = definition.external!.enabled
        if (!record) {
          record = { definition, manifest: definition.manifest, enabled, status: enabled ? 'starting' : 'disabled' }
          this.records.push(record)
          changed = true
          if (enabled && activate) await this.activate(record, [])
        } else if (record.enabled !== enabled) {
          record.definition = definition
          record.enabled = enabled
          changed = true
          if (!enabled) { record.error = this.dispose(record); record.status = record.error ? 'failed' : 'disabled' }
          else if (activate) await this.activate(record, [])
        }
      }
      if (changed) this.publish()
    } catch (error) {
      this.externalError = `Could not load external plugins: ${message(error)}`
      this.publish()
    }
  }

  refreshExternal(): Promise<void> {
    return this.externalRefreshing ??= this.enqueue(() => this.loadExternal(true))
      .finally(() => { this.externalRefreshing = undefined })
  }

  /** Menu visibility changes navigation only; pages, commands and host grants remain active. */
  setPageMenu(pageId: string, patch: Partial<PluginMenuPreferences>): Promise<void> {
    return this.enqueue(async () => {
      const page = this.snapshot.pages.find(p => p.id === pageId)
      if (!page) throw Error('Plugin page is unavailable')
      const next = { ...page.menu, ...patch }
      validateMenu(next)
      this.saveMenu({ ...this.menuOverrides, [pageId]: next })
    })
  }

  resetPageMenu(pageId: string): Promise<void> {
    return this.enqueue(async () => {
      if (!this.snapshot.pages.some(p => p.id === pageId)) throw Error('Plugin page is unavailable')
      const next = { ...this.menuOverrides }
      delete next[pageId]
      this.saveMenu(next)
    })
  }

  private saveMenu(overrides: PluginMenuOverrides) {
    // Publish only after persistence succeeds, leaving the current menu intact on failure.
    this.storage.setItem(PLUGIN_MENU_KEY, JSON.stringify(overrides))
    this.menuOverrides = overrides
    this.menuError = undefined
    this.publish()
  }

  async executeCommand(id: string) {
    const command = this.snapshot.commands.find(c => c.id === id)
    if (!command) throw Error('Plugin command is unavailable')
    await command.run(this.host(command.pluginId))
  }

  /** Isolate a render failure to its owning feature, preserving the shell. */
  fail(id: string, error: unknown) {
    const record = this.records.find(r => r.manifest.id === id)
    if (!record || record.status !== 'ready') return
    const cleanupError = this.dispose(record)
    record.status = 'failed'
    record.error = [message(error), cleanupError].filter(Boolean).join('; ')
    // Dependents must close admission before their required owner is stopped.
    for (const dependent of this.records.filter(r => r.status === 'ready' && r.manifest.requires?.includes(id))) {
      this.fail(dependent.manifest.id, `Dependency ${id} failed`)
    }
    if (record.definition.external) {
      void this.enqueue(async () => {
        try { await record.definition.external!.persist(false); record.enabled = false }
        catch (stopError) { this.externalError = `Could not save failed plugin disablement: ${message(stopError)}` }
        this.publish()
      })
    }
    if (record.definition.native && this.services.native) {
      void this.enqueue(async () => {
        try {
          record.native = await this.services.native!.setEnabled(id, false)
          record.enabled = record.native.enabled
        } catch (stopError) { this.nativeError = `Could not stop failed plugin ${id}: ${message(stopError)}` }
        this.publish()
      })
    }
    this.publish()
  }
}
