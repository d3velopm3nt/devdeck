// Synthetic design-review data only. No DevDeck IPC, credentials or real mail.
import { BUILTIN_FEATURES } from '../../src/plugins/catalogue'
export type PageId =
  | (typeof BUILTIN_FEATURES)[number]['route']
  | 'analytics'
  | 'settings'
export const pages = [
  ...BUILTIN_FEATURES.map((p) => ({
    ...p,
    title:
      p.route === 'connectors'
        ? 'Integrations'
        : p.route === 'connections'
          ? 'Databases'
          : p.route === 'workers'
            ? 'Agents'
            : p.route === 'community'
              ? 'Explore'
              : p.title,
  })),
  {
    id: 'devdeck.analytics',
    route: 'analytics',
    title: 'Analytics',
    icon: 'chart',
    group: 'tools',
    order: 70,
    description: 'Usage and activity over time.',
  },
  {
    id: 'core.settings',
    route: 'settings',
    title: 'Settings',
    icon: 'settings',
    group: 'core',
    order: 99,
    description: 'Preferences and installed plugins.',
  },
] as const
export const groups: { label: string; ids: PageId[] }[] = [
  { label: 'Workspace', ids: ['today', 'team', 'chat', 'projects', 'inbox'] },
  { label: 'Communication', ids: ['mail', 'calendar'] },
  {
    label: 'Build & manage',
    ids: [
      'github',
      'workers',
      'connectors',
      'connections',
      'home',
      'machine',
      'stash',
      'community',
      'analytics',
    ],
  },
]
export type WorkState = 'Queued' | 'Running' | 'Review' | 'Done'
export type Task = {
  id: string
  title: string
  project: string
  owner: string
  state: WorkState
  detail: string
  time: string
}
export const tasks: Task[] = [
  {
    id: 'DD-48',
    title: 'Verify plugin lifecycle on restart',
    project: 'DevDeck',
    owner: 'Verifier',
    state: 'Review',
    detail:
      'Prove enabled plugins resume safely and disabled plugins stay stopped after restart. Review the browser and native checks before approval.',
    time: '09:42',
  },
  {
    id: 'DD-51',
    title: 'Refine the workspace navigation',
    project: 'DevDeck',
    owner: 'Builder',
    state: 'Running',
    detail:
      'Keep one route per feature, reduce secondary tabs and preserve document layouts.',
    time: '10:14',
  },
  {
    id: 'PU-12',
    title: 'Review activation flow',
    project: 'PageUsher',
    owner: 'Manager',
    state: 'Queued',
    detail: 'Verify the invoice-first activation with a synthetic profile.',
    time: 'Today',
  },
  {
    id: 'DD-46',
    title: 'Document package permissions',
    project: 'DevDeck',
    owner: 'Builder',
    state: 'Done',
    detail:
      'Describe the capability review and disabled-by-default package policy.',
    time: 'Yesterday',
  },
  {
    id: 'TX-23',
    title: 'Check release readiness',
    project: 'TrackX',
    owner: 'Verifier',
    state: 'Queued',
    detail: 'Inspect release checklist before the next test.',
    time: 'Tomorrow',
  },
]
export const messages = [
  {
    from: 'Design team',
    subject: 'Navigation review',
    preview: 'The new shell is ready for feedback.',
    body: 'Please take a look at the simplified navigation. We have kept Today focused on decisions, and moved project progress into Work.',
    time: '10:12',
    unread: true,
  },
  {
    from: 'Release bot',
    subject: 'Preview build completed',
    preview: 'All synthetic checks are ready.',
    body: 'The isolated preview build completed. No customer data has been used. Review the package before sharing.',
    time: '09:46',
    unread: true,
  },
  {
    from: 'Project team',
    subject: 'Next planning session',
    preview: 'Agenda: scope and acceptance criteria.',
    body: 'The next planning session will focus on scope, acceptance criteria and the handoff from review to release.',
    time: 'Yesterday',
    unread: false,
  },
]
export const events = [
  { day: 0, time: '09:00', name: 'Plan the week', project: 'DevDeck' },
  { day: 1, time: '11:00', name: 'Review design', project: 'DevDeck' },
  { day: 2, time: '10:00', name: 'Product check-in', project: 'PageUsher' },
  { day: 4, time: '14:00', name: 'Release review', project: 'TrackX' },
]
export const integrations = [
  ['GitHub', 'Source control and issues', 'Connected'],
  ['Mail', 'Read-only mailbox connector', 'Connected'],
  ['Calendar', 'Events and reminders', 'Connected'],
  ['Local MCP', 'Local tools and agent access', 'Review'],
  ['Web search', 'Research capability', 'Disabled'],
]
export const agents = [
  ['Manager', 'Planning and delegation', 'Ready'],
  ['Builder', 'Implementation', 'Running'],
  ['Verifier', 'Independent checks', 'Ready'],
  ['Researcher', 'Read-only investigation', 'Ready'],
]
export const repositories = [
  ['devdeck', 'feature/mail-sync-and-switching', 'Review'],
  ['page-usher', 'pay-by-invoice', 'Running'],
  ['x-platform', 'staging', 'Ready'],
]
export const services = [
  ['DevDeck UI', 'Local web preview', 'Running'],
  ['Worker host', 'Agent processes', 'Running'],
  ['Mail sync', 'Background service', 'Ready'],
  ['Local database', 'SQLite', 'Running'],
]
export const initialEnabled: Record<string, boolean> = Object.fromEntries(
  pages.filter((p) => p.route !== 'settings').map((p) => [p.id, true]),
)
