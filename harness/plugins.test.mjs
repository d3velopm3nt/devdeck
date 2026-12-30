import assert from 'node:assert/strict'
import { test } from 'node:test'
import { PluginRegistry } from '../src/plugins/registry.ts'
import { isPluginDestination, migratePluginDestination, pluginDestination } from '../src/plugins/sdk.ts'
import { PLUGIN_MENU_KEY } from '../src/plugins/menu.ts'
import { BUILTIN_FEATURES } from '../src/plugins/catalogue.ts'
import { pageDestination } from '../src/plugins/sdk.ts'
import nativeDefinitions from '../src/plugins/native-services.json' with { type: 'json' }

const view = () => null
const page = id => ({ id: `${id}/page`, title: 'Example', icon: 'history', group: 'tools', component: view })
const definition = (id, activate = ({ contribute }) => contribute({ pages: [page(id)] }), extra = {}) => ({
  manifest: { id, name: id, description: 'Test feature', version: '1.0.0', apiVersion: 1, runtime: 'bundled', capabilities: [], ...extra }, activate,
})
const memory = initial => {
  const values = new Map(Object.entries(initial ?? {}))
  return { getItem: key => values.get(key) ?? null, setItem: (key, value) => values.set(key, value) }
}
const setup = (definitions, storage = memory(), services = {}) => {
  const navigated = [], reads = []
  const registry = new PluginRegistry(definitions, {
    navigate: destination => navigated.push(destination), usage: { read: async days => { reads.push(days); return { calls: days } } }, ...services,
  }, storage)
  return { registry, storage, navigated, reads }
}

test('external packages load dynamically, use authoritative enablement and retain menu choices through replacement and removal', async () => {
  const state = { enabled: false, version: '1.0.0', installed: true, failSave: false }
  let activations = 0, disposals = 0
  const loaded = () => ({
    ...definition('example.external', ({ contribute, onDispose }) => { activations++; contribute({ pages: [page('example.external')] }); onDispose(() => disposals++) }, { runtime: 'external' }),
    external: { enabled: state.enabled, digest: state.version, source: '/example', persist: async enabled => { if (state.failSave) throw Error('write failed'); state.enabled = enabled } },
  })
  const { registry, storage } = setup([definition('test.bundled')], memory({ 'devdeck.plugins.enabled.v1': '{"example.external":true}' }), {
    external: { load: async () => ({ definitions: state.installed ? [loaded()] : [], errors: [] }) },
  })
  await registry.start()
  assert.equal(registry.getSnapshot().plugins.find(p => p.manifest.id === 'example.external').enabled, false)
  assert.equal(activations, 0)
  state.failSave = true
  await assert.rejects(registry.setEnabled('example.external', true), /write failed/)
  assert.equal(activations, 0)
  state.failSave = false
  await registry.setEnabled('example.external', true)
  await registry.setPageMenu('example.external/page', { group: 'primary', order: -10 })
  assert.equal(activations, 1)
  await registry.setEnabled('example.external', false)
  state.version = '2.0.0'
  await registry.refreshExternal()
  assert.equal(registry.getSnapshot().plugins.find(p => p.manifest.id === 'example.external').external.digest, '2.0.0')
  await registry.setEnabled('example.external', true)
  assert.equal(registry.getSnapshot().pages.find(p => p.id === 'example.external/page').menu.order, -10)
  state.installed = false
  await registry.refreshExternal()
  assert.equal(disposals, 2)
  assert(!registry.getSnapshot().plugins.some(p => p.manifest.id === 'example.external'))
  assert.match(storage.getItem(PLUGIN_MENU_KEY), /example.external/)
})

test('external activation failure closes resources, persists disablement and cannot replace bundled IDs', async () => {
  let enabled = true, disposed = false
  let definitions = [{ ...definition('example.broken', ({ onDispose }) => { onDispose(() => { disposed = true }); throw Error('worker crashed') }, { runtime: 'external' }),
    external: { enabled, digest: 'one', source: '/test', persist: async value => { enabled = value } } }]
  const { registry } = setup([definition('test.bundled')], memory(), { external: { load: async () => ({ definitions, errors: [] }) } })
  await registry.start()
  assert(disposed && !enabled)
  assert.equal(registry.getSnapshot().plugins.find(p => p.manifest.id === 'example.broken').status, 'failed')
  definitions = [{ ...definition('test.bundled', undefined, { runtime: 'external' }), external: { enabled: true, digest: 'collision', source: '/test', persist: async () => {} } }]
  await registry.refreshExternal()
  assert.match(registry.getSnapshot().externalError, /conflicting/)
  assert.equal(registry.getSnapshot().plugins.find(p => p.manifest.id === 'test.bundled').manifest.runtime, 'bundled')
  assert.equal(registry.getSnapshot().plugins.find(p => p.manifest.id === 'test.bundled').status, 'ready')
})

test('external usage is checked by its package-aware host facade and preferences stay within a per-package quota', async () => {
  const reads = []
  const external = { ...definition('example.reader', undefined, { runtime: 'external', capabilities: ['usage.read'] }),
    external: { enabled: true, digest: 'reader', source: '/reader', persist: async () => {} } }
  const { registry, storage } = setup([], memory(), { usage: { read: async () => { throw Error('Unscoped usage read') } },
    external: { load: async () => ({ definitions: [external], errors: [] }), usageRead: async (id, days) => { reads.push([id, days]); return { calls: 2 } } } })
  await registry.start()
  const host = registry.host('example.reader')
  assert.equal((await host.usage.read(7)).calls, 2)
  assert.deepEqual(reads, [['example.reader', 7]])
  host.preferences.set('note', 'saved')
  assert.equal(host.preferences.get('note'), 'saved')
  assert.match(storage.getItem('devdeck.plugins.external-preferences.example.reader'), /saved/)
  assert.throws(() => host.preferences.set('large', 'x'.repeat(8193)), /quota/)
  for (let index = 0; index < 7; index++) host.preferences.set(`chunk-${index}`, 'x'.repeat(8192))
  assert.throws(() => host.preferences.set('overflow', 'x'.repeat(8192)), /quota/)
  await registry.setEnabled('example.reader', false)
  await assert.rejects(host.usage.read(7), /no longer active/)
})

test('registration is atomic, start is idempotent, commands navigate through the host', async () => {
  let finish, activations = 0
  const gate = new Promise(resolve => { finish = resolve })
  const { registry, navigated } = setup([definition('test.feature', async ({ contribute }) => {
    activations++
    contribute({ pages: [page('test.feature')], commands: [{ id: 'test.feature/open', title: 'Open', run: host => host.openPage('test.feature/page') }] })
    await gate
  })])
  const started = registry.start()
  assert.equal(registry.start(), started)
  await new Promise(resolve => setImmediate(resolve))
  assert.equal(registry.getSnapshot().pages.length, 0)
  finish(); await started
  assert.equal(activations, 1)
  assert.equal(registry.getSnapshot().pages.length, 1)
  await registry.executeCommand('test.feature/open')
  assert.deepEqual(navigated, ['plugin:test.feature/page'])
  assert.throws(() => registry.host('test.feature').openPage('test.foreign/page'), /unavailable/)
})

test('activation failure cleans up in reverse order and leaves other plugins working', async () => {
  const disposed = []
  const { registry } = setup([
    definition('test.broken', ({ contribute, onDispose }) => {
      contribute({ pages: [page('test.broken')] })
      onDispose(() => disposed.push(1)); onDispose(() => disposed.push(2))
      throw Error('Fixture activation failure')
    }), definition('test.healthy'),
  ])
  await registry.start()
  assert.deepEqual(disposed, [2, 1])
  assert.deepEqual(registry.getSnapshot().pages.map(p => p.pluginId), ['test.healthy'])
  assert.match(registry.getSnapshot().plugins[0].error, /Fixture activation failure/)
})

test('disable revokes an old host, commands and pending reads; restart preserves enablement and preferences', async () => {
  let finish
  const { registry, storage } = setup([definition('test.feature', ({ contribute }) => contribute({ pages: [page('test.feature')], settings: [{ id: 'test.feature/settings', title: 'Settings', component: view }], commands: [{ id: 'test.feature/open', title: 'Open', run() {} }] }), { capabilities: ['usage.read'] })], memory(), {
    usage: { read: () => new Promise(resolve => { finish = resolve }) },
  })
  await registry.start()
  const host = registry.host('test.feature')
  host.preferences.set('period', '7')
  const pending = host.usage.read(7)
  await registry.setEnabled('test.feature', false)
  finish({ calls: 1 })
  await assert.rejects(pending, /no longer active/)
  assert.equal(host.signal.aborted, true)
  assert.throws(() => host.preferences.get('period'), /no longer active/)
  await assert.rejects(registry.executeCommand('test.feature/open'), /unavailable/)
  assert.equal(registry.getSnapshot().pages.length + registry.getSnapshot().settings.length, 0)
  const restarted = setup([definition('test.feature')], storage).registry
  await restarted.start()
  assert.equal(restarted.getSnapshot().plugins[0].status, 'disabled')
  await restarted.setEnabled('test.feature', true)
  assert.equal(restarted.host('test.feature').preferences.get('period'), '7')
})

test('capabilities and scoped preferences fail closed', async () => {
  const { registry, reads } = setup([definition('test.denied'), definition('test.allowed', undefined, { capabilities: ['usage.read'] })])
  await registry.start()
  await assert.rejects(registry.host('test.denied').usage.read(30), /Missing capability/)
  await assert.rejects(registry.host('test.allowed').usage.read(0), /period/)
  assert.deepEqual(reads, [])
  assert.deepEqual(await registry.host('test.allowed').usage.read(30), { calls: 30 })
  registry.host('test.denied').preferences.set('period', '1')
  assert.equal(registry.host('test.allowed').preferences.get('period'), null)
  assert.throws(() => registry.host('test.allowed').preferences.set('../foreign', 'x'), /Invalid preference key/)
})

test('dependencies activate in order, cannot be disabled while needed, and propagate failures', async () => {
  const activated = []
  const { registry } = setup([
    definition('test.child', () => { activated.push('child') }, { requires: ['test.parent'] }),
    definition('test.parent', () => { activated.push('parent') }),
  ])
  await registry.start()
  assert.deepEqual(activated, ['parent', 'child'])
  await assert.rejects(registry.setEnabled('test.parent', false), /Required by/)
  registry.fail('test.parent', Error('Render failed'))
  assert(registry.getSnapshot().plugins.every(p => p.status === 'failed'))
  assert.throws(() => registry.host('test.child'), /unavailable/)
  await registry.setEnabled('test.child', true)
  assert(registry.getSnapshot().plugins.every(p => p.status === 'ready'))
})

test('disabled, missing and cyclic dependencies do not break independent plugins', async () => {
  const { registry } = setup([
    definition('test.disabled'),
    definition('test.dependent', undefined, { requires: ['test.disabled'] }),
    definition('test.missing', undefined, { requires: ['test.absent'] }),
    definition('test.cycle-a', undefined, { requires: ['test.cycle-b'] }),
    definition('test.cycle-b', undefined, { requires: ['test.cycle-a'] }),
    definition('test.healthy'),
  ], memory({ 'devdeck.plugins.enabled.v1': '{"test.disabled":false}' }))
  await registry.start()
  const states = registry.getSnapshot().plugins
  assert.equal(states[0].status, 'disabled')
  assert(states.slice(1, 5).every(p => p.status === 'failed'))
  assert.match(states[1].error, /disabled/)
  assert.match(states[2].error, /Missing dependency/)
  assert.match(states[3].error, /cycle/)
  assert.equal(states[5].status, 'ready')
})

test('manifest and contribution validation isolate incompatible and malformed plugins', async () => {
  const { registry } = setup([
    definition('test.future', undefined, { apiVersion: 2 }),
    definition('test.permission', undefined, { capabilities: ['everything'] }),
    definition('test.external', undefined, { runtime: 'external' }),
    definition('test.duplicate'), definition('test.duplicate'),
    definition('test.collision', ({ contribute }) => contribute({ pages: [page('test.collision'), page('test.collision')] })),
    definition('test.foreign', ({ contribute }) => contribute({ pages: [page('test.healthy')] })),
    definition('test.healthy'),
  ])
  await registry.start()
  assert(registry.getSnapshot().plugins.slice(0, -1).every(p => p.status === 'failed'))
  assert.deepEqual(registry.getSnapshot().pages.map(p => p.pluginId), ['test.healthy'])
})

test('failed persistence leaves enablement unchanged and saved preference corruption fails closed', async () => {
  let fail = false
  const storage = memory()
  const original = storage.setItem
  storage.setItem = (...args) => { if (fail) throw Error('Disk full'); original(...args) }
  const { registry } = setup([definition('test.feature')], storage)
  await registry.start(); fail = true
  await assert.rejects(registry.setEnabled('test.feature', false), /Disk full/)
  assert.equal(registry.getSnapshot().plugins[0].status, 'ready')
  assert.equal(registry.getSnapshot().plugins[0].enabled, true)
  const corrupted = setup([definition('test.feature')], memory({ 'devdeck.plugins.enabled.v1': 'not json' })).registry
  await corrupted.start()
  assert.equal(corrupted.getSnapshot().plugins[0].enabled, false)
  assert.equal(corrupted.getSnapshot().plugins[0].status, 'failed')
})

test('destination compatibility preserves missing plugin locations for recovery', () => {
  assert.equal(migratePluginDestination('analytics'), 'plugin:devdeck.analytics/overview')
  assert(isPluginDestination('plugin:test.absent/page'))
  assert(!isPluginDestination('plugin:../../foreign/page'))
  assert.throws(() => pluginDestination('arbitrary'), /Invalid plugin page/)
})

test('activation timeout rolls back staged UI, cleans up, and rejects late registration', { timeout: 15000 }, async () => {
  let savedContext, cleaned = 0
  const { registry } = setup([
    definition('test.stalled', async context => {
      savedContext = context
      context.contribute({ pages: [page('test.stalled')] })
      context.onDispose(() => { cleaned++ })
      await new Promise(() => {})
    }),
    definition('test.healthy'),
  ])
  await registry.start()
  assert.match(registry.getSnapshot().plugins[0].error, /timed out/)
  assert.equal(cleaned, 1)
  assert.equal(savedContext.host.signal.aborted, true)
  assert.throws(() => savedContext.contribute({ pages: [page('test.stalled')] }), /no longer active/)
  assert.deepEqual(registry.getSnapshot().pages.map(p => p.pluginId), ['test.healthy'])
})

test('saved enablement with the wrong shape never silently enables features', async () => {
  for (const saved of ['null', '[]', '{"test.feature":"false"}']) {
    const { registry } = setup([definition('test.feature')], memory({ 'devdeck.plugins.enabled.v1': saved }))
    await registry.start()
    assert.equal(registry.getSnapshot().plugins[0].enabled, false)
    assert.equal(registry.getSnapshot().plugins[0].status, 'failed')
  }
})

test('menu customization hides navigation without disabling pages, commands or host access', async () => {
  const { registry, navigated } = setup([definition('test.feature', ({ contribute }) => contribute({
    pages: [page('test.feature')],
    commands: [{ id: 'test.feature/open', title: 'Open', run: host => host.openPage('test.feature/page') }],
  }), { capabilities: ['usage.read'] })])
  await registry.start()
  await registry.setPageMenu('test.feature/page', { visible: false, group: 'shared', order: 5 })
  assert.equal(registry.getSnapshot().navigation.length, 0)
  assert.equal(registry.getSnapshot().pages.length, 1)
  assert.equal(registry.getSnapshot().plugins[0].status, 'ready')
  assert.deepEqual(await registry.host('test.feature').usage.read(7), { calls: 7 })
  await registry.executeCommand('test.feature/open')
  assert.deepEqual(navigated, ['plugin:test.feature/page'])
  await registry.setPageMenu('test.feature/page', { visible: true })
  assert.equal(registry.getSnapshot().navigation[0].group, 'shared')
  assert.equal(registry.getSnapshot().navigation[0].order, 5)
})

test('menu choices survive disable, re-enable and registry restart; reset restores plugin defaults', async () => {
  const definitions = [definition('test.feature')]
  const { registry, storage } = setup(definitions)
  await registry.start()
  await registry.setPageMenu('test.feature/page', { visible: false, group: 'shared', order: -10 })
  await registry.setEnabled('test.feature', false)
  await registry.setEnabled('test.feature', true)
  assert.equal(registry.getSnapshot().navigation.length, 0)
  const restarted = setup(definitions, storage).registry
  await restarted.start()
  assert.deepEqual(restarted.getSnapshot().pages[0].menu, { visible: false, group: 'shared', order: -10 })
  await restarted.resetPageMenu('test.feature/page')
  assert.deepEqual(restarted.getSnapshot().pages[0].menu, { visible: true, group: 'tools', order: 100 })
  assert.equal(restarted.getSnapshot().pages[0].menuCustomized, false)
  assert.equal(restarted.getSnapshot().navigation.length, 1)
})

test('invalid menu edits and persistence failures leave the effective menu intact', async () => {
  let fail = false
  const storage = memory()
  const original = storage.setItem
  storage.setItem = (...args) => { if (fail) throw Error('Storage full'); original(...args) }
  const { registry } = setup([definition('test.feature')], storage)
  await registry.start()
  for (const patch of [{ visible: 'false' }, { group: 'unknown' }, { order: NaN }, { order: 10001 }, { order: 1.5 }]) {
    await assert.rejects(registry.setPageMenu('test.feature/page', patch))
  }
  await assert.rejects(registry.setPageMenu('test.unknown/page', { visible: false }), /unavailable/)
  fail = true
  await assert.rejects(registry.setPageMenu('test.feature/page', { visible: false }), /Storage full/)
  await assert.rejects(registry.resetPageMenu('test.feature/page'), /Storage full/)
  assert.deepEqual(registry.getSnapshot().pages[0].menu, { visible: true, group: 'tools', order: 100 })
  assert.equal(registry.getSnapshot().pages[0].menuCustomized, false)
})

test('corrupt menu preferences use visible defaults and report the failure without disabling plugins', async () => {
  for (const raw of ['invalid', '[]', '{"test.feature/page":{"visible":"false","group":"tools","order":1}}']) {
    const { registry } = setup([definition('test.feature')], memory({ [PLUGIN_MENU_KEY]: raw }))
    await registry.start()
    assert.equal(registry.getSnapshot().plugins[0].status, 'ready')
    assert.equal(registry.getSnapshot().navigation.length, 1)
    assert.match(registry.getSnapshot().menuError, /Using plugin defaults/)
    await registry.resetPageMenu('test.feature/page')
    assert.equal(registry.getSnapshot().menuError, undefined)
  }
})

test('menu configuration is scoped per page and retains preferences for temporarily missing plugins', async () => {
  const storage = memory({ [PLUGIN_MENU_KEY]: JSON.stringify({ 'test.absent/page': { visible: false, group: 'shared', order: 1 } }) })
  const { registry } = setup([definition('test.first'), definition('test.second')], storage)
  await registry.start()
  await registry.setPageMenu('test.first/page', { visible: false })
  assert.deepEqual(registry.getSnapshot().navigation.map(p => p.id), ['test.second/page'])
  assert.equal(JSON.parse(storage.getItem(PLUGIN_MENU_KEY))['test.absent/page'].visible, false)
  await registry.resetPageMenu('test.first/page')
  assert.equal(registry.getSnapshot().navigation.length, 2)
})

test('every bundled feature has a unique stable route and supports legacy and canonical recovery', async () => {
  assert.equal(BUILTIN_FEATURES.length, 15)
  assert.equal(new Set(BUILTIN_FEATURES.map(feature => feature.id)).size, 15)
  assert.equal(new Set(BUILTIN_FEATURES.map(feature => feature.route)).size, 15)
  const definitions = BUILTIN_FEATURES.map(feature => ({
    ...definition(feature.id, ({ contribute }) => contribute({ pages: [{ ...page(feature.id), route: feature.route, group: feature.group, order: feature.order }] })),
    routes: [feature.route],
  }))
  const { registry, navigated } = setup(definitions)
  await registry.start()
  for (const feature of BUILTIN_FEATURES) {
    assert.equal(registry.ownerForDestination(feature.route), feature.id)
    assert.equal(registry.ownerForDestination(`plugin:${feature.id}/page`), feature.id)
    assert.equal(migratePluginDestination(`plugin:${feature.id}/overview`), feature.route)
    assert.equal(pageDestination(registry.getSnapshot().pages.find(p => p.pluginId === feature.id)), feature.route)
    registry.host(feature.id).openPage(`${feature.id}/page`)
    assert.equal(navigated.at(-1), feature.route)
    await registry.setEnabled(feature.id, false)
    assert.equal(registry.ownerForDestination(feature.route), feature.id)
  }
  assert.equal(registry.ownerForDestination('settings'), undefined)
  assert.equal(registry.getSnapshot().pages.length, 0)
})

test('sidebar and overlay ownership follows feature activation; hidden defaults still allow opening pages', async () => {
  const { registry } = setup([definition('test.feature', ({ contribute }) => contribute({
    pages: [{ ...page('test.feature'), sidebar: view, sidebarWidth: 230, keepAlive: true, defaultVisible: false }],
    overlays: [{ id: 'test.feature/dialogs', title: 'Feature dialogs', component: view }],
  }))])
  await registry.start()
  assert.equal(registry.getSnapshot().navigation.length, 0)
  assert.equal(registry.getSnapshot().pages[0].sidebar, view)
  assert.equal(registry.getSnapshot().overlays.length, 1)
  registry.host('test.feature').openPage('test.feature/page')
  await registry.setPageMenu('test.feature/page', { visible: true, group: 'primary' })
  assert.equal(registry.getSnapshot().navigation[0].group, 'primary')
  await registry.setEnabled('test.feature', false)
  assert.equal(registry.getSnapshot().overlays.length, 0)
  assert.equal(registry.getSnapshot().pages.length, 0)
})

test('a failed state flush prevents disablement and preserves persisted enablement and host authority', async () => {
  let fail = true, flushed = 0
  const feature = definition('test.feature')
  feature.beforeDisable = async () => { if (fail) throw Error('Could not save layout'); flushed++ }
  const { registry, storage } = setup([feature])
  await registry.start()
  const host = registry.host('test.feature')
  await assert.rejects(registry.setEnabled('test.feature', false), /Could not save layout/)
  assert.equal(registry.getSnapshot().plugins[0].status, 'ready')
  assert.equal(host.signal.aborted, false)
  assert.equal(storage.getItem('devdeck.plugins.enabled.v1'), null)
  fail = false
  await registry.setEnabled('test.feature', false)
  assert.equal(flushed, 1)
  assert.equal(host.signal.aborted, true)
})

test('invalid, conflicting and undeclared legacy route claims fail without affecting other features', async () => {
  const claim = (id, route) => ({ ...definition(id, ({ contribute }) => contribute({ pages: [{ ...page(id), route }] })), routes: [route] })
  const { registry } = setup([
    claim('test.core', 'settings'), claim('test.first', 'mail'), claim('test.second', 'mail'),
    definition('test.undeclared', ({ contribute }) => contribute({ pages: [{ ...page('test.undeclared'), route: 'github' }] })),
    definition('test.healthy'),
  ])
  await registry.start()
  assert(registry.getSnapshot().plugins.slice(0, 4).every(plugin => plugin.status === 'failed'))
  assert.equal(registry.getSnapshot().plugins[4].status, 'ready')
})

const nativeFixture = initial => {
  const flags = new Map(Object.entries(initial ?? {})), busy = new Set(), calls = []
  let fail = false, failPoll = false
  const snapshot = id => ({ id, enabled: flags.get(id) === true, status: flags.get(id) ? 'running' : busy.has(id) ? 'stopping' : 'stopped', active: !flags.get(id) && busy.has(id) ? 1 : 0, generation: 0, error: null })
  return {
    flags, busy, calls, setFail: value => { fail = value }, setFailPoll: value => { failPoll = value },
    api: {
      bootstrap: async legacy => {
        calls.push(['bootstrap', legacy])
        for (const [id, enabled] of Object.entries(legacy)) if (!flags.has(id)) flags.set(id, enabled)
        return { states: [...flags.keys()].map(snapshot) }
      },
      status: async () => { if (failPoll) throw Error('Fixture status unavailable'); return [...flags.keys()].map(snapshot) },
      setEnabled: async (id, enabled) => {
        calls.push(['setEnabled', id, enabled])
        if (fail) throw Error('Native preference save failed')
        if (enabled && !flags.get(id) && busy.has(id)) throw Error('Native work is still stopping')
        flags.set(id, enabled)
        return snapshot(id)
      },
    },
  }
}
const nativeDefinition = (activate, extra = {}) => ({ ...definition('test.native', activate, extra), native: true })

test('native manifest covers every bundled feature and Analytics exactly once', () => {
  assert.deepEqual(nativeDefinitions.map(d => d.id).sort(), [...BUILTIN_FEATURES.map(d => d.id), 'devdeck.analytics'].sort())
  assert.equal(new Set(nativeDefinitions.map(d => d.id)).size, nativeDefinitions.length)
})

test('native persisted enablement overrides browser mirrors and migrates old flags only once', async () => {
  const native = nativeFixture({ 'test.native': false })
  const { registry } = setup([nativeDefinition()], memory(), { native: native.api })
  await registry.start()
  assert.equal(registry.getSnapshot().plugins[0].status, 'disabled')
  assert.equal(native.calls.some(call => call[0] === 'setEnabled' && call[2] === true), false)
  await registry.setEnabled('test.native', true)
  const restarted = setup([nativeDefinition()], memory({ 'devdeck.plugins.enabled.v1': '{"test.native":false}' }), { native: native.api }).registry
  await restarted.start()
  assert.equal(restarted.getSnapshot().plugins[0].status, 'ready')
  assert.equal(native.flags.get('test.native'), true)
})

test('native disable closes UI but reports stopping until the actual backend confirms completion', async () => {
  const native = nativeFixture()
  const { registry } = setup([nativeDefinition()], memory(), { native: native.api })
  await registry.start()
  const host = registry.host('test.native')
  native.busy.add('test.native')
  await registry.setEnabled('test.native', false)
  assert.equal(host.signal.aborted, true)
  assert.equal(registry.getSnapshot().plugins[0].status, 'stopping')
  assert.equal(registry.getSnapshot().plugins[0].enabled, false)
  assert.equal(registry.getSnapshot().pages.length, 0)
  await assert.rejects(registry.setEnabled('test.native', true), /still stopping/)
  native.busy.clear()
  await registry.refreshNative()
  assert.equal(registry.getSnapshot().plugins[0].status, 'disabled')
  assert.equal(registry.getSnapshot().plugins[0].native.active, 0)
  await registry.setEnabled('test.native', true)
  assert.equal(registry.getSnapshot().plugins[0].status, 'ready')
})

test('native save failure preserves the feature; browser mirror failure cannot undo a confirmed stop', async () => {
  const native = nativeFixture()
  const storage = memory()
  const { registry } = setup([nativeDefinition()], storage, { native: native.api })
  await registry.start()
  native.setFail(true)
  const host = registry.host('test.native')
  await assert.rejects(registry.setEnabled('test.native', false), /Native preference save failed/)
  assert.equal(host.signal.aborted, false)
  assert.equal(registry.getSnapshot().plugins[0].status, 'ready')
  native.setFail(false)
  storage.setItem = () => { throw Error('Browser storage failed') }
  await registry.setEnabled('test.native', false)
  assert.equal(native.flags.get('test.native'), false)
  assert.equal(registry.getSnapshot().plugins[0].status, 'disabled')
  assert.match(registry.getSnapshot().nativeError, /mirror failed/)
})

test('activation/render failures stop native ownership and cannot be restarted by polling', async () => {
  const native = nativeFixture()
  let fail = true
  const { registry } = setup([nativeDefinition(({ contribute }) => {
    if (fail) throw Error('Fixture activation failure')
    contribute({ pages: [page('test.native')] })
  })], memory(), { native: native.api })
  await registry.start()
  assert.equal(native.flags.get('test.native'), false)
  await registry.refreshNative()
  assert.equal(registry.getSnapshot().plugins[0].status, 'failed')
  fail = false
  await registry.setEnabled('test.native', true)
  registry.fail('test.native', Error('Fixture render failure'))
  await registry.refreshNative()
  assert.equal(native.flags.get('test.native'), false)
  assert.equal(registry.getSnapshot().plugins[0].status, 'failed')
})

test('status read failures remain explicit and recover without pretending a native stop occurred', async () => {
  const native = nativeFixture()
  const { registry } = setup([nativeDefinition()], memory(), { native: native.api })
  await registry.start()
  native.setFailPoll(true)
  await registry.refreshNative()
  assert.equal(registry.getSnapshot().plugins[0].enabled, true)
  assert.match(registry.getSnapshot().nativeError, /Cannot confirm native plugin status/)
  native.setFailPoll(false)
  await registry.refreshNative()
  assert.equal(registry.getSnapshot().nativeError, undefined)
})
