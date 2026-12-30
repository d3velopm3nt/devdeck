import { isPluginDestination, type PluginPage } from './sdk.ts'

export interface PluginMenuPreferences {
  visible: boolean
  group: PluginPage['group']
  order: number
}
export type PluginMenuOverrides = Record<string, PluginMenuPreferences>
export const PLUGIN_MENU_KEY = 'devdeck.plugins.menu.v1'

export function defaultMenu(page: PluginPage): PluginMenuPreferences {
  return { visible: page.defaultVisible ?? true, group: page.group, order: page.order ?? 100 }
}

export function validateMenu(value: unknown): asserts value is PluginMenuPreferences {
  if (!value || typeof value !== 'object' || Array.isArray(value)) throw Error('Invalid menu preferences')
  const menu = value as PluginMenuPreferences
  if (typeof menu.visible !== 'boolean') throw Error('Menu visibility must be true or false')
  if (!['primary', 'shared', 'tools'].includes(menu.group)) throw Error('Menu section must be Main, Shared or Tools')
  if (!Number.isSafeInteger(menu.order) || Math.abs(menu.order) > 10000) throw Error('Menu order must be a whole number between -10000 and 10000')
}

export function readMenuOverrides(raw: string | null): PluginMenuOverrides {
  const saved: unknown = JSON.parse(raw ?? '{}')
  if (!saved || typeof saved !== 'object' || Array.isArray(saved)) throw Error('Invalid saved menu preferences')
  const overrides: PluginMenuOverrides = Object.create(null)
  for (const [pageId, value] of Object.entries(saved)) {
    if (!isPluginDestination(`plugin:${pageId}`)) throw Error('Invalid saved menu page ID')
    validateMenu(value)
    overrides[pageId] = { visible: value.visible, group: value.group, order: value.order }
  }
  return overrides
}
