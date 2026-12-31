import { useEffect, useSyncExternalStore } from 'react'
import { callsUsage } from '../lib/ipc'
import { useApp } from '../store'
import { analyticsPlugin } from './analytics'
import { businessWorkspacePlugin } from './business'
import { builtinPlugins } from './builtins'
import { PluginRegistry } from './registry'
import { nativePluginServices } from './native'
import { externalPluginServices } from './external'

// The only catalogue of bundled features. Adding a plugin does not change the shell.
export const plugins = new PluginRegistry([...builtinPlugins, analyticsPlugin, businessWorkspacePlugin], {
  usage: { read: callsUsage },
  native: nativePluginServices,
  external: externalPluginServices((id, error) => plugins.fail(id, error)),
  navigate: destination => useApp.getState().setRailView(destination),
}, {
  getItem: key => localStorage.getItem(key),
  setItem: (key, value) => localStorage.setItem(key, value),
})

export function usePlugins() {
  // Supports isolated host surfaces as well as the main App, including recovery Settings.
  useEffect(() => { void plugins.start() }, [])
  return useSyncExternalStore(plugins.subscribe, plugins.getSnapshot)
}
