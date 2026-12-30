import { useState } from 'react'
import type { PluginViewProps } from '../sdk'
import { defaultPeriod, PERIODS } from './preferences'

export function AnalyticsSettings({ host }: PluginViewProps) {
  const [days, setDays] = useState(() => defaultPeriod(host))
  const [error, setError] = useState('')
  return <label className="flex flex-col gap-2 text-[12px] text-body">
    Default reporting period
    <select aria-label="Default analytics period" className="w-fit rounded border border-line bg-panel px-2 py-1 text-ink" value={days}
      onChange={event => {
        const value = Number(event.target.value)
        try { host.preferences.set('default-period', String(value)); setDays(value); setError('') }
        catch (cause) { setError(String(cause)) }
      }}>
      {PERIODS.map(period => <option key={period} value={period}>{period === 1 ? 'Today' : period === 365 ? 'A year' : `${period} days`}</option>)}
    </select>
    <span className="text-muted">Applies the next time Analytics opens.</span>
    {error && <span role="alert" className="text-err">{error}</span>}
  </label>
}
