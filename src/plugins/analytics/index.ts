import { lazy } from 'react'
import type { PluginDefinition } from '../sdk'

const AnalyticsPage = lazy(() => import('./AnalyticsPage').then(module => ({ default: module.AnalyticsPage })))
const AnalyticsSettings = lazy(() => import('./AnalyticsSettings').then(module => ({ default: module.AnalyticsSettings })))

export const analyticsPlugin: PluginDefinition = {
  native: true,
  manifest: {
    id: 'devdeck.analytics', name: 'Analytics', version: '1.0.0', apiVersion: 1,
    description: 'Model usage and estimated costs across spaces, agents and models.',
    runtime: 'bundled', capabilities: ['usage.read'],
  },
  activate({ contribute }) {
    contribute({
      pages: [{ id: 'devdeck.analytics/overview', title: 'Analytics', icon: 'history', group: 'tools', order: 35, component: AnalyticsPage }],
      settings: [{ id: 'devdeck.analytics/preferences', title: 'Reporting preferences', component: AnalyticsSettings }],
      commands: [{ id: 'devdeck.analytics/open', title: 'Open Analytics', run: host => host.openPage('devdeck.analytics/overview') }],
    })
  },
}
