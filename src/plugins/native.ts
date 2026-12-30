import { invoke } from '@tauri-apps/api/core'
import definitions from './native-services.json'

export interface NativePluginState {
  id: string
  enabled: boolean
  status: 'running' | 'stopping' | 'stopped' | 'failed'
  active: number
  generation: number
  error?: string | null
}
export interface NativePluginServices {
  bootstrap(legacy: Record<string, boolean>): Promise<{ states: NativePluginState[]; error?: string | null }>
  status(): Promise<NativePluginState[]>
  setEnabled(id: string, enabled: boolean): Promise<NativePluginState>
}
export const nativeDefinitions: readonly { id: string; services: string[] }[] = definitions
export const nativePluginServices: NativePluginServices = {
  bootstrap: legacy => invoke('native_plugins_bootstrap', { legacy }),
  status: () => invoke('native_plugins_status'),
  setEnabled: (id, enabled) => invoke('native_plugins_set_enabled', { id, enabled }),
}
