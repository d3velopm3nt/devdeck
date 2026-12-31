/** Stable IDs and legacy routes. Data only: safe to import before the app store. */
export const BUILTIN_FEATURES = [
  { id: 'devdeck.today', route: 'today', title: 'Today', icon: 'schedule', group: 'primary', order: 10, description: 'Daily overview, reminders and activity.' },
  { id: 'devdeck.work', route: 'team', title: 'Work', icon: 'check', group: 'primary', order: 20, description: 'Goals, work items, teams and run review.' },
  { id: 'devdeck.chat', route: 'chat', title: 'Chat', icon: 'ai', group: 'primary', order: 30, description: 'Assistant conversations and voice interface.' },
  { id: 'devdeck.spaces', route: 'projects', title: 'Spaces', icon: 'workspace', group: 'primary', order: 40, description: 'Explorer, document layout, terminals and project pages.' },
  { id: 'devdeck.inbox', route: 'inbox', title: 'Inbox', icon: 'inbox', group: 'shared', order: 0, description: 'Requests, decisions and activity requiring attention.' },
  { id: 'devdeck.connectors', route: 'connectors', title: 'Connectors', icon: 'puzzle', group: 'shared', order: 10, description: 'Connection catalogue, bindings and diagnostics.' },
  { id: 'devdeck.github', route: 'github', title: 'GitHub', icon: 'github', group: 'shared', order: 20, description: 'Repository overview, issues and GitHub activity.' },
  { id: 'devdeck.calendar', route: 'calendar', title: 'Calendar', icon: 'schedule', group: 'shared', order: 30, description: 'Calendar views, filters and event editing.' },
  { id: 'devdeck.mail', route: 'mail', title: 'Mail', icon: 'mail', group: 'shared', order: 40, description: 'Mailboxes, contacts, message composition and account editing.' },
  { id: 'devdeck.agents', route: 'workers', title: 'Agents & Teams', icon: 'agent', group: 'tools', order: 10, description: 'Agent directory, team builder and discovery.' },
  { id: 'devdeck.operations', route: 'home', title: 'Operations', icon: 'home', group: 'tools', order: 20, description: 'Services, terminal sessions, logs and system overview.' },
  { id: 'devdeck.databases', route: 'connections', title: 'Databases', icon: 'database', group: 'tools', order: 30, description: 'Database connections, query history and connection editor.' },
  { id: 'devdeck.stash', route: 'stash', title: 'Stash', icon: 'stash', group: 'tools', order: 40, description: 'Clipboard vault, search, filters and captured items.' },
  { id: 'devdeck.machine', route: 'machine', title: 'Machine', icon: 'machine', group: 'tools', order: 50, description: 'Installed software, package management and machine setup.' },
  { id: 'devdeck.community', route: 'community', title: 'Community', icon: 'puzzle', group: 'tools', order: 60, description: 'MCP tools, community integrations and discovery.' },
] as const

export type BuiltinFeatureRoute = typeof BUILTIN_FEATURES[number]['route']
