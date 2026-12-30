import { createElement, lazy } from 'react'
import { BUILTIN_FEATURES } from './catalogue'
import { saveLayout } from '../lib/dock'
import type { BuiltinFeatureRoute, PluginDefinition, PluginPage } from './sdk'

const views: Record<BuiltinFeatureRoute, PluginPage['component']> = {
  today: lazy(() => import('../components/Today').then(m => ({ default: m.Today }))),
  team: lazy(() => import('../components/team/TeamPage').then(m => ({ default: m.TeamPage }))),
  chat: lazy(() => import('../components/thread/AssistantThread').then(m => ({ default: m.AssistantThread }))),
  projects: lazy(() => import('../Dock').then(m => ({ default: m.Dock }))),
  inbox: lazy(() => import('../components/InboxPage').then(m => ({ default: m.InboxPage }))),
  connectors: lazy(() => import('../components/connectors/ConnectorsPage').then(m => ({ default: m.ConnectorsPage }))),
  github: lazy(() => import('../components/GitHubPage').then(m => ({ default: m.GitHubPage }))),
  calendar: lazy(() => import('../components/CalendarPage').then(m => ({ default: m.CalendarPage }))),
  mail: lazy(() => import('./legacy/MailPage').then(m => ({ default: m.MailPage }))),
  workers: lazy(() => import('../components/agents/AgentsPage').then(m => ({ default: m.AgentsPage }))),
  home: lazy(() => import('../components/Home').then(m => ({ default: m.Home }))),
  connections: lazy(() => import('../components/ConnectionsView').then(m => ({ default: m.ConnectionsView }))),
  stash: lazy(() => import('../components/StashView').then(m => ({ default: m.StashView }))),
  machine: lazy(() => import('../components/MachineSetup').then(m => ({ default: m.MachineSetup }))),
  community: lazy(() => import('../components/CommunityView').then(m => ({ default: () => createElement(m.CommunityView) }))),
}
const sidebars: Partial<Record<BuiltinFeatureRoute, PluginPage['sidebar']>> = {
  projects: lazy(() => import('../shell/ExplorerSidebar').then(m => ({ default: m.ExplorerSidebar }))),
  mail: lazy(() => import('../components/MailSidebar').then(m => ({ default: m.MailSidebar }))),
  calendar: lazy(() => import('../components/CalendarSidebar').then(m => ({ default: m.CalendarSidebar }))),
  stash: lazy(() => import('../components/StashSidebar').then(m => ({ default: m.StashSidebar }))),
  connections: lazy(() => import('../components/ConnectionsSidebar').then(m => ({ default: m.ConnectionsSidebar }))),
}
const overlays: Partial<Record<BuiltinFeatureRoute, PluginPage['component']>> = {
  mail: lazy(() => import('./legacy/ShellEffects').then(m => ({ default: m.MailShell }))),
  connections: lazy(() => import('./legacy/ShellEffects').then(m => ({ default: m.DatabaseShell }))),
  github: lazy(() => import('./legacy/ShellEffects').then(m => ({ default: m.GitHubShell }))),
  stash: lazy(() => import('./legacy/ShellEffects').then(m => ({ default: m.StashShell }))),
}
const widths: Partial<Record<BuiltinFeatureRoute, number>> = { mail: 250, calendar: 236, stash: 230, connections: 250 }

/** Trusted adapters preserve existing data/controllers while moving shell ownership into plugins. */
export const builtinPlugins: PluginDefinition[] = BUILTIN_FEATURES.map(feature => ({
  native: true,
  manifest: {
    id: feature.id, name: feature.title, description: feature.description,
    version: '1.0.0', apiVersion: 1, runtime: 'bundled', capabilities: [],
  },
  routes: [feature.route],
  async beforeDisable() {
    if (feature.route === 'projects') {
      await saveLayout('__autosave_v2__')
    }
  },
  activate({ contribute }) {
    contribute({
      pages: [{
        id: `${feature.id}/overview`, route: feature.route, title: feature.title, icon: feature.icon,
        group: feature.group, order: feature.order, component: views[feature.route],
        defaultVisible: feature.route !== 'community',
        sidebar: sidebars[feature.route], sidebarWidth: widths[feature.route], keepAlive: feature.route === 'projects',
      }],
      commands: [{ id: `${feature.id}/open`, title: `Open ${feature.title}`, run: host => host.openPage(`${feature.id}/overview`) }],
      overlays: overlays[feature.route] ? [{ id: `${feature.id}/shell`, title: `${feature.title} shell`, component: overlays[feature.route]! }] : [],
    })
  },
}))
