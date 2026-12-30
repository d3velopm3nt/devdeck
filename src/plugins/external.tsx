import { useEffect, useRef } from 'react'
import { invoke } from '@tauri-apps/api/core'
import type { PluginDefinition, PluginHost, PluginManifest, PluginViewProps, UsageReport } from './sdk'
import { createSandbox } from './externalBridge'

export interface ExternalSurface { id: string; title: string; entry: string; group: 'primary' | 'shared' | 'tools'; order: number }
export interface ExternalManifest extends PluginManifest {
  runtime: 'external'
  pages: ExternalSurface[]
  settings: ExternalSurface[]
  commands: { id: string; title: string }[]
  background?: string | null
}
export interface ExternalPackage { manifest: ExternalManifest; files: Record<string, string>; source: string; digest: string }
export interface ExternalDescriptor { manifest: ExternalManifest; source: string; digest: string; enabled: boolean; previous_version?: string | null }
export interface ExternalCatalog { plugins: ExternalDescriptor[]; broken: { id: string; error: string }[] }
export const externalPackages = {
  inspect: (path: string) => invoke<ExternalPackage>('external_plugins_inspect', { path }),
  install: (path: string, digest: string) => invoke<ExternalDescriptor>('external_plugins_install', { path, digest }),
  list: () => invoke<ExternalCatalog>('external_plugins_list'),
  read: (id: string, digest: string) => invoke<ExternalPackage>('external_plugins_read', { id, digest }),
  setEnabled: (id: string, enabled: boolean) => invoke<void>('external_plugins_set_enabled', { id, enabled }),
  uninstall: (id: string) => invoke<void>('external_plugins_uninstall', { id }),
  rollback: (id: string) => invoke<void>('external_plugins_rollback', { id }),
}

export function externalDefinition(pkg: ExternalPackage, descriptor: ExternalDescriptor, fail: (id: string, error: unknown) => void): PluginDefinition {
  let background: ReturnType<typeof createSandbox> | undefined
  const commands = pkg.manifest.commands.map(command => command.id)
  const run = async (id: string) => {
    if (!background) throw Error('Plugin has no background command handler')
    return background.command(id)
  }
  const surface = (entry: string, title: string) => function ExternalView({ host }: PluginViewProps) {
    const container = useRef<HTMLDivElement>(null)
    useEffect(() => {
      const sandbox = createSandbox({ content: pkg.files[entry], host, title, commands, command: run, fail: error => fail(pkg.manifest.id, error) })
      container.current!.append(sandbox.frame)
      return sandbox.dispose
    }, [host])
    return <div ref={container} className="h-full min-h-80 w-full" />
  }
  return {
    manifest: pkg.manifest,
    external: { enabled: descriptor.enabled, digest: pkg.digest, source: pkg.source, previousVersion: descriptor.previous_version,
      persist: enabled => externalPackages.setEnabled(pkg.manifest.id, enabled) },
    async activate({ host, contribute, onDispose }) {
      if (pkg.manifest.background) {
        background = createSandbox({ content: pkg.files[pkg.manifest.background], background: true, host,
          title: `${pkg.manifest.name} background`, commands, fail: error => fail(pkg.manifest.id, error) })
        background.frame.hidden = true
        background.frame.style.display = 'none'
        document.body.append(background.frame)
        const owned = background
        onDispose(() => { owned.dispose(); if (background === owned) background = undefined })
        await owned.ready
      }
      contribute({
        pages: pkg.manifest.pages.map(page => ({ ...page, icon: 'puzzle' as const, component: surface(page.entry, page.title) })),
        settings: pkg.manifest.settings.map(setting => ({ id: setting.id, title: setting.title, component: surface(setting.entry, setting.title) })),
        commands: pkg.manifest.commands.map(command => ({ ...command, run: async (_host: PluginHost) => { await run(command.id) } })),
      })
    },
  }
}

const cache = new Map<string, { digest: string; package: ExternalPackage }>()
export const externalPluginServices = (fail: (id: string, error: unknown) => void) => ({
  usageRead: (id: string, days: number) => invoke<UsageReport>('external_plugins_usage', { id, days }),
  async load() {
    const catalog = await externalPackages.list()
    const definitions: PluginDefinition[] = [], errors = catalog.broken.map(item => `${item.id}: ${item.error}`)
    for (const descriptor of catalog.plugins) {
      try {
        let cached = cache.get(descriptor.manifest.id)
        if (cached?.digest !== descriptor.digest) {
          cached = { digest: descriptor.digest, package: await externalPackages.read(descriptor.manifest.id, descriptor.digest) }
          cache.set(descriptor.manifest.id, cached)
        }
        definitions.push(externalDefinition(cached.package, descriptor, fail))
      } catch (error) { errors.push(`${descriptor.manifest.id}: ${String(error)}`) }
    }
    for (const id of cache.keys()) if (!catalog.plugins.some(item => item.manifest.id === id)) cache.delete(id)
    return { definitions, errors, broken: catalog.broken }
  },
})
