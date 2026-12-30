import type { PluginHost } from '../sdk'

export const PERIODS = [1, 7, 30, 365] as const
export function defaultPeriod(host: PluginHost) {
  const days = Number(host.preferences.get('default-period'))
  return PERIODS.some(period => period === days) ? days : 30
}
