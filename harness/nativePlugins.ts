// Mock only the native IPC boundary; the UI uses the production registry.
import definitions from '../src/plugins/native-services.json'

const KEY = 'fixture.native.plugins'
const read = (): Record<string, boolean> => JSON.parse(localStorage.getItem(KEY) ?? '{}')
const state = (id: string, enabled: boolean) => ({
  id, enabled, status: enabled ? 'running' : localStorage.getItem('fixture.native.busy') === id ? 'stopping' : 'stopped',
  active: !enabled && localStorage.getItem('fixture.native.busy') === id ? 1 : 0, generation: 0, error: null,
})
export function nativePluginInvoke(command: string, args?: Record<string, unknown>) {
  if (command === 'native_plugins_bootstrap') {
    if (!localStorage.getItem(KEY)) {
      const legacy = (args?.legacy ?? {}) as Record<string, boolean>
      localStorage.setItem(KEY, JSON.stringify(Object.fromEntries(definitions.map(definition => [definition.id, legacy[definition.id] === true]))))
    }
    return { states: definitions.map(definition => state(definition.id, read()[definition.id] === true)), definitions, error: null }
  }
  if (command === 'native_plugins_status') return definitions.map(definition => state(definition.id, read()[definition.id] === true))
  if (command === 'native_plugins_set_enabled') {
    const id = String(args?.id)
    if (!definitions.some(definition => definition.id === id)) throw Error('Unknown native plugin')
    const saved = read()
    if (args?.enabled && !saved[id] && localStorage.getItem('fixture.native.busy') === id) throw Error('Native work is still stopping')
    saved[id] = args?.enabled === true
    localStorage.setItem(KEY, JSON.stringify(saved))
    return state(id, saved[id])
  }
  throw Error('Unknown native plugin command')
}
