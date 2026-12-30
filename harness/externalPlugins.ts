// Only the package persistence boundary is mocked. The installer, registry,
// isolation bridge, page HTML and dedicated background worker are production code.
import manifest from '../examples/plugins/focus-notes/devdeck-plugin.json'
import notes from '../examples/plugins/focus-notes/notes.html?raw'
import settings from '../examples/plugins/focus-notes/settings.html?raw'
import background from '../examples/plugins/focus-notes/background.js?raw'
import type { ExternalPackage, ExternalDescriptor } from '../src/plugins/external'

interface Item { package: ExternalPackage; enabled: boolean; previous?: ExternalPackage }
const key = 'fixture.external.installed'
const saved = (): Record<string, Item> => JSON.parse(localStorage.getItem(key) ?? '{}')
const save = (items: Record<string, Item>) => {
  if (localStorage.getItem('fixture.external.save-error')) throw Error('Fixture package storage unavailable')
  localStorage.setItem(key, JSON.stringify(items))
}
const source = (): ExternalPackage => {
  if (localStorage.getItem('fixture.external.invalid')) throw Error('Unsupported package API version')
  const version = localStorage.getItem('fixture.external.version') ?? '1.0.0'
  const crash = localStorage.getItem('fixture.external.crash')
  const heartbeat = localStorage.getItem('fixture.external.heartbeat')
  return { manifest: { ...manifest, version, runtime: 'external', requires: [], capabilities: [],
    pages: manifest.pages.map(page => ({ ...page, group: 'tools' })),
    settings: manifest.settings.map(setting => ({ ...setting, group: 'tools', order: 100 })) },
    files: { 'notes.html': notes, 'settings.html': settings, 'background.js': crash ? 'throw Error("Fixture background crash")' : `${background}\n${heartbeat ? "let tick = 0; setInterval(() => { devdeck.preferences.set('heartbeat', String(++tick)); }, 250);" : ''}` },
    source: 'fixture/focus-notes', digest: `fixture-focus-notes-${version}-${crash ?? 'healthy'}-${heartbeat ?? 'idle'}` }
}
const descriptor = (item: Item): ExternalDescriptor => ({ manifest: item.package.manifest, enabled: item.enabled,
  source: item.package.source, digest: item.package.digest, previous_version: item.previous?.manifest.version })

export function externalPluginInvoke(command: string, args: Record<string, unknown> = {}): unknown {
  const items = saved(), id = String(args.id ?? '')
  const item = items[id]
  switch (command) {
    case 'external_plugins_list': return { plugins: Object.values(items).map(descriptor), broken: [] }
    case 'external_plugins_inspect': return source()
    case 'external_plugins_read':
      if (!item || item.package.digest !== args.digest) throw Error('Package changed')
      return item.package
    case 'external_plugins_install': {
      const pkg = source(), old = items[pkg.manifest.id]
      if (pkg.digest !== args.digest) throw Error('Package changed after review; review it again')
      if (old?.enabled) throw Error('Disable the plugin before updating it')
      if (old?.package.manifest.version === pkg.manifest.version) throw Error('This version is already installed')
      const next = { package: pkg, enabled: false, previous: old?.package }
      items[pkg.manifest.id] = next; save(items); return descriptor(next)
    }
    case 'external_plugins_set_enabled':
      if (!item) throw Error('Plugin is not installed')
      item.enabled = !!args.enabled; save(items); return null
    case 'external_plugins_uninstall':
      if (item?.enabled) throw Error('Disable the plugin before uninstalling')
      delete items[id]; save(items); return null
    case 'external_plugins_rollback': {
      if (!item?.previous || item.enabled) throw Error('Disable the plugin before rolling back')
      const previous = item.previous
      item.previous = item.package; item.package = previous; save(items); return null
    }
    default: throw Error(`Unknown external fixture command: ${command}`)
  }
}
