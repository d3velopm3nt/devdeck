// Central Zustand store: one store, sliced by concern. Event handlers
// (App.tsx) push backend events in; components subscribe to slices.

import { create } from 'zustand'
import { isPluginDestination, migratePluginDestination, type PluginDestination } from './plugins/sdk'
import { useLive } from './liveStore'
import * as ipc from './lib/ipc'
import type { GitInfo } from './lib/ipc'
import type { Layer } from './lib/calendarLayers'
import { themeById, type ThemeId } from './lib/themes'
import { findNode, projectOf, resolveDir, serviceDir, subtreeIds } from './lib/tree'
import type {
  CommandDef,
  LayoutDef,
  ProfileDef,
  PtyInfo,
  Recent,
  ServiceDef,
  ShellDef,
  ConnDef,
  AssistantNote,
  ComposeDraft,
  MailAccount,
  MailLabel,
  MailBody,
  MailContact,
  MailCounts,
  MailMessage,
  MailSyncProgress,
  MailQuery,
  QueryResult,
  SavedQuery,
  Activity,
  StashCounts,
  StashEdit,
  StashFilter,
  StashItem,
  StashStatus,
  SvcState,
  TreeNode,
} from './lib/types'

/** Day, week, month, year — the only thing that differs between calendar
 *  views is the window they ask for. */
export type CalView = 'day' | 'week' | 'month' | 'year'

export type Theme = 'dark' | 'light'
export type RailView =
  /// The front door: the day, and what wants you in it. Merges the channels
  /// that used to speak separately — approvals, bots, mail, reminders.
  | 'today'
  /// The old front door, now a dev dashboard under Tools. Kept whole rather
  /// than deleted: services, terminals and the master log are still worth a
  /// page, just not the first one.
  | 'home'
  | 'inbox'
  | 'chat'
  /// Team: goals, features and work. Which of the three is open is the
  /// rail's sub-menu, so it is state here rather than inside the page.
  | 'team'
  /// The people: the assistant, the bots, the agents.
  /// The hands: workers you own, the skills they draw on, and their runs.
  | 'workers'
  /// What the AI is costing, across every space.
  | 'github'
  | 'activity'
  | 'sessions'
  | PluginDestination
  | 'calendar'
  /// Email: accounts, threads, contacts. A place you work out of, which is
  /// why it sits with Calendar rather than with the Inbox — the Inbox is
  /// what the team needs from you.
  | 'mail'
  /// The tree. Called Spaces on the rail; the id stayed to keep saved
  /// preferences and every existing link working.
  | 'projects'
  | 'stash'
  | 'connections'
  | 'connectors'
  /// Open-source skills, agents and tools for your bots. Sits above Machine
  /// because the pairing is the point: Machine installs for you, this
  /// installs for them.
  | 'community'
  | 'machine'
  | 'settings'
export type BottomTab = 'logs' | 'processes' | 'events' | 'calls' | 'schedules'

/** What the Stash view is currently showing. `noProject` narrows to clips
 *  captured outside any project (the sidebar's "no project" tag). */
export interface StashFilters {
  filter: StashFilter
  itemType: string
  /** Exact user tag name ('' = any). */
  tag: string
  projectId: number | null
  noProject: boolean
  query: string
}
/** The slide-over editor sheet target: which entity kind, its id (0 = new),
 *  and the project to pre-select for new items. */
export interface SheetState {
  kind: 'command' | 'service' | 'profile'
  id: number
  projectId: number | null
}

export interface AppState {
  // data
  nodes: TreeNode[]
  commands: CommandDef[]
  services: ServiceDef[]
  profiles: ProfileDef[]
  layouts: LayoutDef[]
  shells: ShellDef[]
  terminals: PtyInfo[]
  svcStates: Record<number, SvcState>
  recents: Recent[]
  /** Git branch info per project node id (only repos appear). */
  gitByNode: Record<number, GitInfo>
  /** Uncommitted paths per project node. Absent means not asked yet, which
   *  is not the same as zero — only a project we counted appears here. */
  changesByNode: Record<number, number>
  /** Background auto-fetch of git status (learns what's to pull). */
  gitMonitorEnabled: boolean
  /** Minutes between background fetches when monitoring is on. */
  gitMonitorIntervalMin: number

  /** Why the last workspace/tree read failed, or null when it succeeded. An
   *  empty deck and a *failed* read must never look the same: the Explorer
   *  shows this instead of "No workspaces yet", so a load that didn't happen
   *  can't be mistaken for data that isn't there. */
  treeError: string | null
  /** A tree read is in flight and we have nothing to show yet. */
  treeLoading: boolean

  // ui
  selectedNodeId: number | null
  /** The workspace the Explorer is currently showing. Workspaces are switched,
   *  not browsed in the tree. */
  activeWorkspaceId: number | null
  spaceScopeId: number | null
  setSpaceScope: (id: number | null) => void
  /** Scopes the Explorer to one solution. Null = show the whole workspace. */
  activeSolutionId: number | null
  hotkey: string
  /** The words offered when labelling a node. Free text is still allowed —
   *  this is a shortlist you maintain, not a set of kinds the app enforces. */
  labels: string[]
  /** Node ids you have opened, most recent first. A convenience list, so it
   *  lives in localStorage rather than the vault — losing it costs nothing. */
  recent: number[]
  /** How many of them the rail shows. */
  recentLimit: number
  /** Request the Log viewer to filter its output. `n` bumps so asking for
   *  the same thing twice still refocuses. `search` also drives its text
   *  box — that's how a stacktrace clip jumps you to matching log lines. */
  logFocus: { serviceId: number | 'all'; n: number; search?: string } | null
  /** The chosen theme's id; applied as data-theme on <html>, persisted to
   *  settings. One of `THEMES` in lib/themes.ts. */
  theme: ThemeId
  /** Which rail view the shell is showing. */
  railView: RailView
  /** The slide-over editor sheet, or null when closed. */
  sheet: SheetState | null
  /** Bottom bar (Logs/Processes) UI state — global across rail views. */
  bottomTab: BottomTab
  bottomCollapsed: boolean

  // derived helpers
  selectedNode: () => TreeNode | null
  selectedProject: () => TreeNode | null
  activeWorkspace: () => TreeNode | null
  /** Node whose subtree scopes the panels: the selection, else the workspace. */
  scopeNode: () => TreeNode | null
  /** Effective port for a service: its saved health_port, else the live port
   *  the monitor detected for the running process (null if neither). */
  servicePort: (id: number) => number | null

  // loaders
  refreshTree: () => Promise<void>
  refreshCommands: () => Promise<void>
  refreshServices: () => Promise<void>
  refreshProfiles: () => Promise<void>
  refreshLayouts: () => Promise<void>
  refreshTerminals: () => Promise<void>
  refreshRecents: () => Promise<void>
  /** Resolve the current git branch for every project node into `gitByNode`. */
  refreshGit: () => Promise<void>
  /** Count uncommitted paths for every project node into `changesByNode`. */
  refreshChanges: () => Promise<void>
  /** Fetch remote-tracking refs for the active workspace's repos, then update
   *  ahead/behind. This is the networked monitoring pass. */
  fetchGitStatus: () => Promise<void>
  /** Persist + apply the git-monitor settings. */
  setGitMonitor: (enabled: boolean, intervalMin: number) => Promise<void>
  bootstrap: () => Promise<void>
  /** Re-run the startup load. Wired to the Explorer's "Retry" button and to
   *  the automatic retry after a failed first read. */
  retryBootstrap: () => Promise<void>

  // event ingestion — logs and stats live in `useLive` (liveStore.ts)
  /** Persist the monitor-detected port into any running service that has no
   *  health_port set — so an imported service gets its port automatically. */
  adoptDetectedPorts: () => void
  updateSvcState: (s: SvcState) => void
  markPtyExited: (id: number) => void

  setSelectedNode: (id: number | null) => void
  setActiveWorkspace: (id: number | null) => void
  setActiveSolution: (id: number | null) => void
  /** Create a solution in the active workspace. Shared so the rail and the
   *  Explorer cannot drift into two different creation paths. */
  createSolution: (name: string) => Promise<TreeNode | null>
  setHotkey: (h: string) => void
  refreshLabels: () => Promise<void>
  touchRecent: (id: number) => void
  setRecentLimit: (n: number) => Promise<void>
  saveLabels: (list: string[]) => Promise<void>
  /** By id, never by name: a service you called "mail" and the mail system
   *  stream are two sources that share a display name. */
  focusServiceLogs: (serviceId: number) => void
  /** Reveal the Logs tab filtered to `term` across every source. */
  searchLogs: (term: string) => void
  setTheme: (t: ThemeId) => Promise<void>
  setRailView: (v: RailView) => void
  openSheet: (s: SheetState) => void
  closeSheet: () => void
  /** Reveal the bottom bar on the given tab (expands if collapsed). */
  showBottom: (tab: BottomTab) => void
  setBottomTab: (tab: BottomTab) => void
  setBottomCollapsed: (collapsed: boolean) => void

  /** Which Settings tab to land on, when something else sends you there. */
  settingsTab: string | null
  setSettingsTab: (tab: string | null) => void
  /** "Make a new one-off at this moment" — set by the calendar, consumed by
   *  the scheduler, which is the only thing that knows how to draw the form. */
  newScheduleAt: number | null
  setNewScheduleAt: (at: number | null) => void

  // Calendar — which day you are looking at, how finely, and what you have
  // switched off. It lives here rather than in the page because the sidebar
  // shows the same day from outside it: two copies of "which Tuesday" is one
  // copy too many.
  calAnchor: number
  calView: CalView
  calSlot: number
  /** Layers you have hidden. Empty means everything shows. */
  calHidden: Layer[]
  setCalAnchor: (at: number) => void
  setCalView: (view: CalView) => void
  setCalSlot: (min: number) => void
  toggleCalLayer: (id: Layer) => void

  // Stash — the clip vault. The list carries previews only; `stashDetail`
  // holds the one selected row with its full content fetched on demand.
  stashItems: StashItem[]
  stashCounts: StashCounts | null
  stashStatus: StashStatus | null
  stashFilters: StashFilters
  stashSelectedId: number | null
  stashDetail: StashItem | null
  stashLoading: boolean
  /** The detail pane is in edit mode. Set when you create a note, so a blank
   *  one opens ready to type into rather than as an empty card. */
  stashEditing: boolean
  setStashEditing: (editing: boolean) => void
  refreshStash: () => Promise<void>
  refreshStashCounts: () => Promise<void>
  refreshStashStatus: () => Promise<void>
  setStashFilters: (patch: Partial<StashFilters>) => void
  selectStashItem: (id: number | null) => Promise<void>
  /** A clip was just captured — re-read the list if the view is showing.
   *  Debounced, so a bulk import doesn't requery once per file. */
  ingestStashItem: () => void
  /** The debounced body of `ingestStashItem`; not called directly. */
  doIngest: () => void
  toggleStashPin: (id: number) => Promise<void>
  deleteStashItem: (id: number) => Promise<void>
  setStashCapture: (enabled: boolean) => Promise<void>
  /** Save a title/content/note edit. Rejects with the backend's reason when
   *  the new content is secret-shaped — callers should surface it. */
  updateStashItem: (edit: StashEdit) => Promise<void>
  /** Write a note from scratch and select it. */
  createStashNote: (title: string, content: string) => Promise<void>
  addStashTags: (id: number, input: string) => Promise<void>
  removeStashTag: (id: number, name: string) => Promise<void>

  /** The activity stream — every source writes to it, everything reads it. */
  activity: Activity[]
  refreshActivity: () => Promise<void>
  /** What has been read, by row id — `activity:12`, `approval:ab`. Absent
   *  means nobody has said, which is unread. */
  inboxRead: Record<string, boolean>
  /** Whether the two reads above have come back. Until they have, nothing
   *  counts as unread — see `unread` in lib/inbox. */
  inboxLoaded: boolean
  /** The moment before which history counts as read. Set once, from the old
   *  single-timestamp scheme, so upgrading does not resurrect a month of
   *  failures as unread. */
  inboxFloor: number
  refreshInbox: () => Promise<void>
  /** Mark rows read, or unread again. */
  markInbox: (items: string[], read: boolean) => Promise<void>
  /// Which of Team's three views is open. A sub-menu on the rail, not tabs
  /// on the page — one navigation, not two.
  teamTab: TeamTab
  setTeamTab: (t: TeamTab) => void
  workItemFocusId: string | null
  focusWorkItem: (id: string) => void
  /// Which area Today is narrowed to, or null for all of them.
  ///
  /// On the view, not above it. The workspace tabs tried to be one frame every
  /// view sat inside, and only four of thirteen honoured it — so picking
  /// *Life* still showed you everyone's calendar. A filter that belongs to one
  /// page can be honest about what it narrows; a global one cannot.
  todayArea: number | null
  setTodayArea: (id: number | null) => void
  /** The most recent thing worth interrupting for, until it is dismissed. */
  toast: Activity | null
  dismissToast: () => void
  pushActivity: (a: Activity) => void

  /** The goal you are on, or null. One at a time, app-wide: the point of
   *  focusing is that the *other* spaces go quiet. */
  focus: ipc.Focus | null
  refreshFocus: () => Promise<void>
  startFocus: (goal: string, nodeId: number | null) => Promise<void>
  /** `held` is what the inbox counted — it is the only thing that knows. */
  endFocus: (held: number) => Promise<void>

  /** Every `_bot.md` in the vault. */
  bots: ipc.Bot[]
  refreshBots: () => Promise<void>

  // Connections — the SQL layer.
  connections: ConnDef[]
  connQueries: SavedQuery[]
  connSelectedId: number | null
  connSql: string
  connResult: QueryResult | null
  connRunning: boolean
  /** Reachability per connection, shown the way service status is. */
  connStatus: Record<number, 'ok' | 'bad' | 'unknown' | 'testing'>
  /** Which connection the editor sheet is on (0 = new), or null when closed. */
  connEditing: number | null

  // ---- mail ----
  mailAccounts: MailAccount[]
  mailMessages: MailMessage[]
  mailCounts: MailCounts | null
  mailQuery: MailQuery
  /** Labels on the server. Listed cheaply; their mail is fetched on demand. */
  mailLabels: MailLabel[]
  refreshMailLabels: () => Promise<void>
  /** Open a label: fetch its mail if we have never done so, then filter to it. */
  openMailLabel: (label: MailLabel | null) => Promise<void>
  mailSelectedId: number | null
  mailBody: MailBody | null
  mailNotes: AssistantNote[]
  mailSyncing: boolean
  /** A mailbox was opened and its mail has not arrived yet. */
  mailLoading: boolean
  /** Last sync/send failure, shown rather than swallowed. */
  mailError: string
  /** Which account the editor sheet is on (0 = new), or null when closed. */
  mailAccountEditing: number | null
  /** Compose sheet state; null when closed. */
  mailCompose: ComposeDraft | null
  mailContacts: MailContact[]
  mailContactSelectedId: number | null
  /** Mail sidebar shows the mailboxes or the address book. */
  mailPane: 'mail' | 'contacts'
  refreshMail: () => Promise<void>
  refreshMailAccounts: () => Promise<void>
  refreshMailContacts: () => Promise<void>
  setMailQuery: (patch: Partial<MailQuery>) => Promise<void>
  /** Put down a failure you have read. Forgets the message, not the fault. */
  clearMailError: () => void
  selectMailMessage: (id: number | null) => Promise<void>
  syncMail: (accountId?: number) => Promise<void>
  ingestMailSync: (p: MailSyncProgress) => void
  toggleMailFlag: (id: number) => Promise<void>
  archiveMailMessage: (id: number) => Promise<void>
  deleteMailMessage: (id: number) => Promise<void>
  openMailAccountEditor: (id: number | null) => void
  openCompose: (draft?: Partial<ComposeDraft>) => void
  closeCompose: () => void
  updateCompose: (patch: Partial<ComposeDraft>) => void
  sendCompose: () => Promise<void>
  replyToSelected: () => void
  selectContact: (id: number | null) => void
  saveContact: (def: MailContact) => Promise<void>
  linkContact: (id: number, nodeId: number | null) => Promise<void>
  setMailPane: (p: 'mail' | 'contacts') => void
  /** Open one of a contact's messages in Mail, in the folder it lives in. */
  openContactMessage: (msg: MailMessage) => Promise<void>
  setAssistantStatus: (id: number, status: AssistantNote['status']) => Promise<void>
  refreshConnections: () => Promise<void>
  refreshConnQueries: () => Promise<void>
  selectConnection: (id: number | null) => Promise<void>
  setConnSql: (sql: string) => void
  runConnQuery: () => Promise<void>
  testConnection: (id: number) => Promise<void>
  openConnEditor: (id: number | null) => void
  closeConnEditor: () => void

  // Machine Setup. Held here rather than in the component because
  // `machine_status` shells out to winget and scoop and takes seconds — with
  // component-local state, every trip to another rail view and back paid that
  // cost again.
  machinePkgs: ipc.MachinePackage[]
  machineWinget: string[]
  machineScoop: string[]
  machineAvail: { winget: boolean; scoop: boolean }
  machineLoading: boolean
  /** 0 = never loaded. Used to skip the slow path on remount. */
  machineLoadedAt: number
  /** Seed + list the catalog and read installed state. No-op once loaded
   *  unless `force`. */
  loadMachine: (seed: ipc.MachinePackage[], force?: boolean) => Promise<void>
  refreshMachinePkgs: () => Promise<void>

  // Project Setup: a start blocked on a "prepare" prompt (missing tools /
  // bootstrap), plus a passive "install this missing tool" hint from errors.
  setupPrompt: { svc: ServiceDef; setup: ipc.ProjectSetup; dir: string } | null
  requestStartService: (svc: ServiceDef) => Promise<void>
  dismissSetup: () => void
  installHint: ipc.RequiredTool | null
  setInstallHint: (t: ipc.RequiredTool | null) => void
}

// Pick the most likely user-facing port from a process's listeners: prefer a
// conventional dev-server port, else the lowest non-privileged one.
const bestPort = (ports?: number[]): number | null => {
  if (!ports || ports.length === 0) return null
  const sorted = [...ports].sort((a, b) => a - b)
  return sorted.find((p) => p >= 3000 && p <= 9999) ?? sorted.find((p) => p >= 1024) ?? sorted[0]
}

// Services we're currently writing an auto-detected port to (in-flight guard so
// the 2s stats tick doesn't queue duplicate saves).
const adoptingPorts = new Set<number>()

/** Trailing-edge timer for `ingestStashItem`. */
let ingestTimer: number | undefined

import { CAPTURE_BOTTOM, CAPTURE_TEAM_TAB, CAPTURE_WORKSPACE, CAPTURE_RAIL } from './lib/devCapture'

/// Seeded, not fixed: the list lives in settings and you edit it there.
// Business and Personal lead because they are the two that *change behaviour*
// rather than just reading on a pill: a bot in a Personal space starts quiet and
// out of work hours. The rest are descriptive.
const DEFAULT_LABELS = [
  'Business',
  'Personal',
  'Product',
  'Topic',
  'Client',
  'Area',
  'Service',
  'Archive',
]
const LABELS_KEY = 'node_labels'
const RECENT_LIMIT_KEY = 'recent_limit'
const RECENT_KEY = 'devdeck.recent'

const loadRecent = (): number[] => {
  try {
    const v = JSON.parse(localStorage.getItem(RECENT_KEY) ?? '[]')
    return Array.isArray(v) ? v.filter((n) => typeof n === 'number') : []
  } catch {
    return []
  }
}

/// Goals, Features and Work are three questions about the same rows; Bots is
/// who answers them. They are tabs of one page because moving between "what is
/// being worked on" and "who is working on it" was a trip through the rail.
const RAIL_KEY = 'devdeck.railView'

export type TeamTab = 'goals' | 'features' | 'work' | 'bots' | 'workflows' | 'messages' | 'runs' | 'history'
const TEAM_KEY = 'devdeck.team.tab'
const loadTeamTab = (): TeamTab => {
  if (CAPTURE_TEAM_TAB) return CAPTURE_TEAM_TAB as TeamTab
  // Bots had a rail entry of its own until it came back to Team; someone
  // whose last view was that one lands on the tab it became.
  if (localStorage.getItem(RAIL_KEY) === 'bots') return 'bots'
  if (localStorage.getItem(RAIL_KEY) === 'messages') return 'messages'
  if (localStorage.getItem(RAIL_KEY) === 'sessions') return 'runs'
  if (localStorage.getItem(RAIL_KEY) === 'activity') return 'history'
  const v = localStorage.getItem(TEAM_KEY)
  return v === 'messages' || v === 'features' || v === 'work' || v === 'bots' || v === 'workflows' || v === 'goals' || v === 'runs' || v === 'history' ? v : 'work'
}

/** When the Inbox was last looked at. Kept locally rather than in the database
 *  because it is about this screen, not about the work. */
const SEEN_KEY = 'devdeck.inbox.seen'
const loadSeen = () => Number(localStorage.getItem(SEEN_KEY) ?? 0) || 0
/// Every rail view, in one place. The old hand-written comparison chain did not
/// include new views, so a view added later would be written to localStorage,
/// fail validation on the next launch, and silently drop the user back to Home.
const RAIL_VIEWS: readonly RailView[] = [
  'today',
  'home',
  'inbox',
  'chat',
  'team',
  'github',
  'activity',
  'sessions',
  'workers',
  'calendar',
  // Mail and Community were missing, which is exactly the failure the note
  // above describes: both were written to localStorage, both failed
  // validation on the next launch, and both dropped you back on Home.
  'mail',
  'projects',
  'stash',
  'connections',
  'connectors',
  'community',
  'machine',
  'settings',
]

/// Set once, when a copy that predates Today first opens.
const TODAY_KEY = 'devdeck.rail.movedToToday'

/// Today's area chip. Absent means all of them, which is the default: you
/// open the day and see the whole day, and narrowing is a visible act.
const TODAY_AREA_KEY = 'devdeck.today.area'
const loadTodayArea = (): number | null => {
  const v = Number(localStorage.getItem(TODAY_AREA_KEY))
  return Number.isFinite(v) && v > 0 ? v : null
}

const loadRailView = (): RailView => {
  if (CAPTURE_RAIL) return migratePluginDestination(CAPTURE_RAIL) as RailView
  const stored = localStorage.getItem(RAIL_KEY)
  const saved = stored ? migratePluginDestination(stored) : null
  // Bots moved back into Team, and 'bots' is no longer a rail view at all —
  // so this reads the raw string rather than a RailView. Somebody's stored
  // value still means something, and translating it beats failing it, which
  // would drop them on Today with no explanation.
  if (saved === 'bots' || saved === 'messages' || saved === 'sessions' || saved === 'activity') return 'team'
  if (saved === 'members') return 'workers'
  const v = saved as RailView | null
  // Home became Today. Moved once, not every launch: after this, landing on
  // the dashboard is a choice somebody made and it is kept.
  if (v === 'home' && !localStorage.getItem(TODAY_KEY)) {
    localStorage.setItem(TODAY_KEY, '1')
    return 'today'
  }
  // Preserve unavailable plugin destinations so the host can explain what is missing.
  return v && (RAIL_VIEWS.includes(v) || isPluginDestination(v)) ? v : 'today'
}

const AW_KEY = 'devdeck.activeWorkspace'
const loadActiveWs = (): number | null => {
  // Screenshot harness: which workspace tab is open decides what the tree can
  // show, so a capture has to be able to say.
  if (CAPTURE_WORKSPACE) return Number(CAPTURE_WORKSPACE)
  const v = Number(localStorage.getItem(AW_KEY))
  return Number.isFinite(v) && v > 0 ? v : null
}
const persistActiveWs = (id: number | null) => {
  try {
    localStorage.setItem(AW_KEY, id != null ? String(id) : '')
  } catch {
    /* storage unavailable */
  }
}
// Keep the active workspace pointing at a real workspace (first one as fallback).
const resolveActiveWs = (nodes: TreeNode[], current: number | null): number | null => {
  const workspaces = nodes.filter((n) => n.kind === 'workspace')
  if (current != null && workspaces.some((w) => w.id === current)) return current
  return workspaces[0]?.id ?? null
}

const errText = (e: unknown) => (e instanceof Error ? e.message : String(e))

// A first read can lose a race with the backend's own startup. Retrying on a
// short backoff means an existing workspace still appears on its own, without
// the user having to create a new one to jog the tree — while `treeError`
// keeps saying, honestly, that the load has not succeeded yet.
const TREE_RETRY_MS = [300, 900, 2500]
let treeRetryTimer: number | undefined
/// Reject if a call has not answered in `ms`.
///
/// A rejected promise reaches the retry ladder; a promise that never settles
/// does not. The tree hung on "Loading your workspaces…" forever whenever the
/// scan's *reply* went missing rather than the scan failing — Tauri drops
/// in-flight callbacks when the IPC transport switches under it, which is a
/// thing that happens on a reload. Nothing on screen could tell that apart
/// from a scan still running, because there is nothing to tell it apart with.
///
/// Generous on purpose: a first scan of a large vault is slow, and turning a
/// slow answer into an error would be its own kind of lying.
function within<T>(p: Promise<T>, ms: number, what: string): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const t = window.setTimeout(
      () => reject(new Error(`${what} did not answer within ${Math.round(ms / 1000)}s.`)),
      ms,
    )
    p.then(
      (v) => {
        window.clearTimeout(t)
        resolve(v)
      },
      (e) => {
        window.clearTimeout(t)
        reject(e)
      },
    )
  })
}

let treeRetries = 0

// Mail: the newest list request, and how many syncs this window is waiting on.
let mailRequest = 0
let mailCountRequest = 0
/** Lists already read, by mailbox and filter. Shown at once on the way back,
 *  then replaced by a fresh read, so it is never the last word. */
const mailSeen = new Map<string, MailMessage[]>()
const mailKey = (q: MailQuery) => JSON.stringify([q.account_id, q.group, q.label, q.chip, q.search])
let mailSyncs = 0
const scheduleTreeRetry = () => {
  const delay = TREE_RETRY_MS[treeRetries]
  if (delay == null) return
  treeRetries += 1
  window.clearTimeout(treeRetryTimer)
  treeRetryTimer = window.setTimeout(() => void useApp.getState().refreshTree(), delay)
}

export const useApp = create<AppState>((set, get) => ({
  nodes: [],
  commands: [],
  services: [],
  profiles: [],
  layouts: [],
  shells: [],
  terminals: [],
  svcStates: {},
  recents: [],
  gitByNode: {},
  changesByNode: {},
  gitMonitorEnabled: true,
  gitMonitorIntervalMin: 5,
  treeError: null,
  treeLoading: true,
  selectedNodeId: null,
  activeWorkspaceId: loadActiveWs(),
  spaceScopeId: loadTodayArea(),
  setSpaceScope: (id) => {
    if (id == null) localStorage.removeItem(TODAY_AREA_KEY)
    else localStorage.setItem(TODAY_AREA_KEY, String(id))
    if (id != null) persistActiveWs(id)
    set({
      spaceScopeId: id,
      todayArea: id,
      ...(id == null ? {} : { activeWorkspaceId: id }),
      selectedNodeId: null,
      activeSolutionId: null,
    })
  },
  activeSolutionId: null,
  labels: DEFAULT_LABELS,
  recent: loadRecent(),
  recentLimit: 3,
  hotkey: 'ctrl+shift+Space',
  theme: 'dark',
  railView: loadRailView(),
  sheet: null,
  bottomTab: (CAPTURE_BOTTOM as BottomTab) ||
    (localStorage.getItem('devdeck.bottom.tab') as BottomTab) ||
    'logs',
  bottomCollapsed: CAPTURE_BOTTOM ? false : localStorage.getItem('devdeck.bottom.collapsed') === '1',
  logFocus: null,

  selectedNode: () => {
    const { nodes, selectedNodeId } = get()
    return findNode(nodes, selectedNodeId)
  },

  // Nearest project for the current selection (itself if a project, else
  // walk up; a folder's owning app).
  selectedProject: () => {
    const { nodes, selectedNodeId } = get()
    return projectOf(nodes, findNode(nodes, selectedNodeId))
  },

  activeWorkspace: () => {
    const { nodes, activeWorkspaceId } = get()
    return findNode(nodes, activeWorkspaceId)
  },

  scopeNode: () => {
    const { nodes, selectedNodeId, activeWorkspaceId } = get()
    return findNode(nodes, selectedNodeId) ?? findNode(nodes, activeWorkspaceId)
  },

  servicePort: (id) => {
    const { services } = get()
    const { stats } = useLive.getState()
    const saved = services.find((s) => s.id === id)?.health_port
    if (saved != null) return saved
    const st = stats.find((s) => s.kind === 'service' && s.id === id)
    return bestPort(st?.ports)
  },

  refreshTree: async () => {
    set({ treeLoading: true })
    try {
      // The folders are the truth; SQLite is the index they are read into.
      // A scan is what refreshes the tree, so a folder made outside the app
      // shows up on the next read rather than never.
      const nodes = await within(ipc.vaultScan(), 30_000, 'Reading the workspace tree')
      const activeWorkspaceId = resolveActiveWs(nodes, get().activeWorkspaceId)
      persistActiveWs(activeWorkspaceId)
      treeRetries = 0
      window.clearTimeout(treeRetryTimer)
      const scope = get().spaceScopeId
      if (scope != null && !nodes.some(n => n.id === scope)) get().setSpaceScope(null)
      set({ nodes, activeWorkspaceId, treeError: null, treeLoading: false })
      void get().refreshGit()
    } catch (e) {
      // Keep whatever we already had on screen and say the read failed. The
      // one thing we must never do is fall through to `nodes: []`, which
      // renders as "No workspaces yet" over a database that still has them.
      console.error('devdeck: could not read the workspace tree', e)
      set({ treeError: errText(e), treeLoading: false })
      scheduleTreeRetry()
    }
  },
  refreshCommands: async () => set({ commands: await ipc.commandsList() }),
  refreshServices: async () => set({ services: await ipc.servicesList() }),
  refreshProfiles: async () => set({ profiles: await ipc.profilesList() }),
  refreshLayouts: async () => set({ layouts: await ipc.layoutsList() }),
  refreshTerminals: async () => set({ terminals: await ipc.ptyList() }),
  refreshRecents: async () => set({ recents: await ipc.recentsList() }),
  refreshGit: async () => {
    const { nodes } = get()
    const projects = nodes.filter((n) => n.kind === 'project')
    const entries = await Promise.all(
      projects.map(async (p) => {
        const dir = resolveDir(nodes, p)
        if (!dir) return [p.id, null] as const
        try {
          return [p.id, await ipc.gitInfo(dir)] as const
        } catch {
          return [p.id, null] as const
        }
      }),
    )
    const gitByNode: Record<number, GitInfo> = {}
    for (const [id, info] of entries) if (info?.is_repo) gitByNode[id] = info
    set({ gitByNode })
    void get().refreshChanges()
  },

  refreshChanges: async () => {
    const { nodes, gitByNode } = get()
    // Only repositories, and only ones we already know are repositories:
    // `git status` on a folder that is not one is a process spawned to be
    // told nothing, once per folder, on every tree refresh.
    const projects = nodes.filter((n) => n.kind === 'project' && gitByNode[n.id]?.is_repo)
    const entries = await Promise.all(
      projects.map(async (p) => {
        const dir = resolveDir(nodes, p)
        if (!dir) return [p.id, null] as const
        try {
          return [p.id, (await ipc.gitChanges(dir)).length] as const
        } catch {
          // A count we could not take is left out rather than shown as zero:
          // "nothing to commit" is a claim, and we would be guessing at it.
          return [p.id, null] as const
        }
      }),
    )
    const changesByNode: Record<number, number> = {}
    for (const [id, n] of entries) if (n != null) changesByNode[id] = n
    set({ changesByNode })
  },
  fetchGitStatus: async () => {
    const { nodes, activeWorkspaceId } = get()
    // Only the active workspace's projects — bounds the network work.
    const inWs = new Set(activeWorkspaceId != null ? subtreeIds(nodes, activeWorkspaceId) : [])
    const projects = nodes.filter((n) => n.kind === 'project' && inWs.has(n.id))
    for (const p of projects) {
      const dir = resolveDir(nodes, p)
      if (!dir) continue
      try {
        const info = await ipc.gitFetch(dir) // sequential: don't spawn N gits at once
        if (info?.is_repo) set((st) => ({ gitByNode: { ...st.gitByNode, [p.id]: info } }))
      } catch {
        /* offline / no creds — leave the last-known status in place */
      }
    }
  },
  setGitMonitor: async (enabled, intervalMin) => {
    const iv = Math.max(1, Math.round(intervalMin) || 5)
    set({ gitMonitorEnabled: enabled, gitMonitorIntervalMin: iv })
    await Promise.all([
      ipc.settingSet('git_monitor_enabled', enabled ? '1' : '0'),
      ipc.settingSet('git_monitor_interval_min', String(iv)),
    ])
  },

  bootstrap: async () => {
    // Every load stands on its own. This used to be one `Promise.all` over
    // fourteen calls destructured into a single `set` — so *any* one of them
    // rejecting threw the whole thing away, left `nodes` at its `[]` default,
    // and painted "No workspaces yet" over an intact database. Nothing then
    // retried, which is why creating a workspace (and its `refreshTree`) was
    // what made the existing one reappear.
    //
    // The tree is read through `refreshTree`, which owns `treeError` and the
    // retry; the rest degrade to their empty value and log, because a missing
    // shell list should not be able to hide your projects.
    const soft = <T,>(p: Promise<T>, empty: T, what: string): Promise<T> =>
      p.then(
        (v) => v,
        (e) => {
          console.error(`devdeck: startup load failed (${what})`, e)
          return empty
        },
      )

    const tree = get().refreshTree()
    const [commands, services, profiles, layouts, shells, terminals, states, logs, recents, hotkey, gitEnabled, gitInterval, savedTheme] =
      await Promise.all([
        soft(ipc.commandsList(), [], 'commands'),
        soft(ipc.servicesList(), [], 'services'),
        soft(ipc.profilesList(), [], 'profiles'),
        soft(ipc.layoutsList(), [], 'layouts'),
        soft(ipc.shellsDetect(), [], 'shells'),
        soft(ipc.ptyList(), [], 'terminals'),
        soft(ipc.svcStates(), [], 'service states'),
        soft(ipc.logsRecent(2000), [], 'logs'),
        soft(ipc.recentsList(), [], 'recents'),
        soft(ipc.settingGet('hotkey'), null, 'hotkey'),
        soft(ipc.settingGet('git_monitor_enabled'), null, 'git monitor'),
        soft(ipc.settingGet('git_monitor_interval_min'), null, 'git interval'),
        soft(ipc.settingGet('app_theme'), null, 'theme'),
      ])
    const svcStates: Record<number, SvcState> = {}
    for (const s of states) svcStates[s.id] = s
    useLive.getState().setLogs(logs)
    set({
      commands,
      services,
      profiles,
      layouts,
      shells,
      terminals,
      svcStates,
      recents,
      hotkey: hotkey ?? 'ctrl+shift+Space',
      // Default monitoring on; only an explicit '0' disables it.
      gitMonitorEnabled: gitEnabled == null ? true : gitEnabled !== '0',
      gitMonitorIntervalMin: Math.max(1, Number(gitInterval) || 5),
      // An id we no longer ship — or one an older build never wrote — falls
      // back to the default rather than leaving <html> unthemed.
      theme: themeById(savedTheme).id,
    })
    document.documentElement.dataset.theme = themeById(savedTheme).id
    await tree
    void get().refreshActivity()
    void get().refreshFocus()
    void get().refreshBots()
    // Feature-owned cache hydration is performed by each enabled plugin's shell.
  },
  retryBootstrap: async () => {
    treeRetries = 0
    window.clearTimeout(treeRetryTimer)
    await get().bootstrap()
  },

  adoptDetectedPorts: () => {
    const { services } = get()
    const { stats } = useLive.getState()
    for (const st of stats) {
      if (st.kind !== 'service' || !st.ports || st.ports.length === 0) continue
      const svc = services.find((s) => s.id === st.id)
      if (!svc || svc.health_port != null || adoptingPorts.has(st.id)) continue
      const port = bestPort(st.ports)
      if (port == null) continue
      adoptingPorts.add(st.id)
      void ipc
        .serviceSave({ ...svc, health_port: port })
        .then(() => get().refreshServices())
        .catch(() => {})
        .finally(() => adoptingPorts.delete(st.id))
    }
  },
  updateSvcState: (s) => set((st) => ({ svcStates: { ...st.svcStates, [s.id]: s } })),
  markPtyExited: (id) =>
    set((st) => ({
      terminals: st.terminals.map((t) => (t.id === id ? { ...t, alive: false } : t)),
    })),

  settingsTab: null,
  setSettingsTab: (settingsTab) => set({ settingsTab }),
  newScheduleAt: null,
  setNewScheduleAt: (newScheduleAt) => set({ newScheduleAt }),

  calAnchor: Date.now(),
  calView: (localStorage.getItem('devdeck.calendar.view') as CalView) || 'day',
  calSlot: Number(localStorage.getItem('devdeck.calendar.slot')) || 15,
  calHidden: [],
  setCalAnchor: (calAnchor) => set({ calAnchor }),
  setCalView: (calView) => {
    localStorage.setItem('devdeck.calendar.view', calView)
    set({ calView })
  },
  setCalSlot: (calSlot) => {
    localStorage.setItem('devdeck.calendar.slot', String(calSlot))
    set({ calSlot })
  },
  toggleCalLayer: (id) =>
    set((st) => ({
      calHidden: st.calHidden.includes(id)
        ? st.calHidden.filter((x) => x !== id)
        : [...st.calHidden, id],
    })),

  stashItems: [],
  stashCounts: null,
  stashStatus: null,
  stashFilters: { filter: 'all', itemType: '', tag: '', projectId: null, noProject: false, query: '' },
  stashSelectedId: null,
  stashDetail: null,
  stashLoading: false,
  stashEditing: false,
  setStashEditing: (stashEditing) => set({ stashEditing }),

  refreshStash: async () => {
    const f = get().stashFilters
    set({ stashLoading: true })
    try {
      const stashItems = await ipc.stashList({
        query: f.query,
        filter: f.filter,
        item_type: f.itemType,
        tag: f.tag,
        project_id: f.projectId,
        no_project: f.noProject,
      })
      set({ stashItems })
      // Keep a selection only while it's still in the list; otherwise fall
      // back to the newest clip so the detail pane is never stale or blank.
      const { stashSelectedId } = get()
      const keep = stashSelectedId != null && stashItems.some((i) => i.id === stashSelectedId)
      if (!keep) await get().selectStashItem(stashItems[0]?.id ?? null)
    } finally {
      set({ stashLoading: false })
    }
  },
  refreshStashCounts: async () => set({ stashCounts: await ipc.stashCounts() }),
  refreshStashStatus: async () => set({ stashStatus: await ipc.stashStatus() }),
  setStashFilters: (patch) => {
    set((st) => ({ stashFilters: { ...st.stashFilters, ...patch } }))
    void get().refreshStash()
  },
  selectStashItem: async (id) => {
    set({ stashSelectedId: id, stashDetail: null, stashEditing: false })
    if (id == null) return
    try {
      const stashDetail = await ipc.stashGet(id)
      // A slower fetch for an item you've already navigated away from must
      // not overwrite the newer selection.
      if (get().stashSelectedId === id) set({ stashDetail })
    } catch {
      /* deleted from under us — the list refresh will catch up */
    }
  },
  ingestStashItem: () => {
    if (get().railView !== 'stash') return
    // Coalesce: importing a folder of screenshots fires one event per file,
    // and re-running the whole query per event would thrash the list while
    // you are trying to read it.
    window.clearTimeout(ingestTimer)
    ingestTimer = window.setTimeout(() => get().doIngest(), 250)
  },
  doIngest: () => {
    void get().refreshStash()
    void get().refreshStashCounts()
    // Another window (the capture toast) may have edited the open item. Patch
    // the detail in place rather than re-selecting, which would blank it.
    const id = get().stashSelectedId
    if (id != null) {
      void ipc
        .stashGet(id)
        .then((d) => {
          if (get().stashSelectedId === id) set({ stashDetail: d })
        })
        .catch(() => {})
    }
  },
  toggleStashPin: async (id) => {
    const item = get().stashItems.find((i) => i.id === id)
    if (!item) return
    await ipc.stashPin(id, !item.pinned)
    await Promise.all([get().refreshStash(), get().refreshStashCounts()])
    if (get().stashSelectedId === id) await get().selectStashItem(id)
  },
  deleteStashItem: async (id) => {
    await ipc.stashDelete(id)
    if (get().stashSelectedId === id) set({ stashSelectedId: null, stashDetail: null })
    await Promise.all([get().refreshStash(), get().refreshStashCounts()])
  },
  setStashCapture: async (enabled) => {
    await ipc.stashSetEnabled(enabled)
    await get().refreshStashStatus()
  },
  updateStashItem: async (edit) => {
    // Let the rejection propagate: the editor shows the reason inline, which
    // is the whole point of refusing a secret rather than silently dropping it.
    const item = await ipc.stashUpdate(edit)
    set({ stashDetail: item })
    await Promise.all([get().refreshStash(), get().refreshStashCounts()])
  },
  createStashNote: async (title, content) => {
    const item = await ipc.stashCreateNote(title, content)
    // Clear filters that would hide the note you just wrote.
    set((st) => ({
      stashFilters: { ...st.stashFilters, filter: 'all', itemType: '', tag: '', query: '' },
      stashSelectedId: item.id,
      stashDetail: item,
    }))
    await Promise.all([get().refreshStash(), get().refreshStashCounts()])
    await get().selectStashItem(item.id)
    set({ stashEditing: true })
  },
  // Both tag actions patch `stashDetail` in place from the returned list
  // rather than re-selecting the item. Re-selecting blanks the detail pane for
  // a beat, which unmounts the tag input mid-keystroke and loses whatever you
  // were typing after the comma.
  addStashTags: async (id, input) => {
    const tags = await ipc.stashTagAdd(id, [input])
    set((st) => ({
      stashDetail: st.stashDetail?.id === id ? { ...st.stashDetail, tags } : st.stashDetail,
    }))
    await Promise.all([get().refreshStash(), get().refreshStashCounts()])
  },
  removeStashTag: async (id, name) => {
    const tags = await ipc.stashTagRemove(id, name)
    set((st) => ({
      stashDetail: st.stashDetail?.id === id ? { ...st.stashDetail, tags } : st.stashDetail,
      // Removing the last use prunes the tag, so a filter on it would strand
      // the view on an empty list.
      stashFilters:
        st.stashFilters.tag === name ? { ...st.stashFilters, tag: '' } : st.stashFilters,
    }))
    await Promise.all([get().refreshStash(), get().refreshStashCounts()])
  },

  activity: [],
  refreshActivity: async () => set({ activity: await ipc.activityList(60) }),
  teamTab: loadTeamTab(),
  workItemFocusId: null,
  focusWorkItem: (id) => { get().setSpaceScope(null); get().setTeamTab('work'); set({ workItemFocusId:id }) },
  setTeamTab: (t) => {
    localStorage.setItem(RAIL_KEY, 'team')
    localStorage.setItem(TEAM_KEY, t)
    set({ teamTab: t, railView: 'team' })
  },
  todayArea: loadTodayArea(),
  setTodayArea: (id) => get().setSpaceScope(id),
  inboxRead: {},
  inboxFloor: 0,
  inboxLoaded: false,
  refreshInbox: async () => {
    // The old scheme's timestamp becomes the floor, once, and then the
    // database owns it. Reading it here rather than at boot keeps the
    // migration where the feature is.
    // On a cold start the backend may not be answering yet. A failed read
    // here used to leave an empty map, which reads as "nothing has ever been
    // read" — a full inbox of false alarms. So it retries, and says plainly
    // whether it ever got an answer.
    for (let go = 0; go < 4; go++) {
      try {
        const floor = await ipc.inboxFloorSeed(loadSeen())
        const marks = await ipc.inboxMarks()
        const inboxRead: Record<string, boolean> = {}
        for (const m of marks) inboxRead[m.item] = m.read
        set({ inboxRead, inboxFloor: floor, inboxLoaded: true })
        return
      } catch (e) {
        if (go === 3) {
          console.warn('[inbox] could not read what has been read:', e)
          return
        }
        await new Promise((r) => setTimeout(r, 400 * (go + 1)))
      }
    }
  },
  markInbox: async (items, read) => {
    if (items.length === 0) return
    // Optimistic: the click is the decision, and a round trip before the row
    // changes makes marking a page of them feel broken.
    set((st) => {
      const inboxRead = { ...st.inboxRead }
      for (const i of items) inboxRead[i] = read
      return { inboxRead }
    })
    await ipc.inboxMark(items, read).catch(() => {})
  },
  toast: null,
  dismissToast: () => set({ toast: null }),
  pushActivity: (a) => {
    // One account's result, not the end of the sync: a sync of every account
    // announces each in turn. Treating the first as the last stopped the
    // spinner on the account that failed, while the rest were still fetching.
    // `ingestMailSync` hears the end.
    if (a.kind === 'mail') {
      void get().refreshMail()
      void get().refreshMailAccounts()
      void get().refreshMailContacts()
    }

    set((st) => ({
      activity: [a, ...st.activity].slice(0, 60),
      // Only the clock interrupts. Everything else in the feed happened
      // because you just did something, and a toast for your own click is
      // noise you learn to dismiss without reading — which is how the one
      // that mattered gets dismissed too.
      // Suppressed only when you are already looking at where it lands:
      // Home for something that merely happened, the Inbox for a failure.
      //
      // Mail is the exception, and earns it: a sync takes long enough that
      // you have looked away, so "it finished" is news rather than an echo of
      // your own click. A failure is news wherever you are standing.
      toast:
        a.kind === 'mail' ||
        ((a.kind === 'schedule' || a.kind === 'bot') &&
          st.railView !== (a.ok ? 'home' : 'inbox'))
          ? a
          : st.toast,
    }))
  },

  focus: null,
  refreshFocus: async () => set({ focus: await ipc.focusCurrent() }),
  startFocus: async (goal, nodeId) => {
    set({ focus: await ipc.focusStart(goal, nodeId) })
    await get().refreshActivity()
  },
  endFocus: async (held) => {
    await ipc.focusEnd(held)
    set({ focus: null })
    await get().refreshActivity()
  },

  bots: [],
  refreshBots: async () => set({ bots: await ipc.botsList() }),

  connections: [],
  connQueries: [],
  connSelectedId: null,
  connSql: '',
  connResult: null,
  connRunning: false,
  connStatus: {},
  connEditing: null,

  mailAccounts: [],
  mailMessages: [],
  mailCounts: null,
  mailQuery: { group: 'inbox', chip: 'all', search: '', account_id: null, label: null },
  mailLabels: [],
  mailSelectedId: null,
  mailBody: null,
  mailNotes: [],
  mailSyncing: false,
  mailLoading: false,
  mailError: '',
  mailAccountEditing: null,
  mailCompose: null,
  mailContacts: [],
  mailContactSelectedId: null,
  mailPane: 'mail',

  refreshConnections: async () => {
    const connections = await ipc.connList()
    set({ connections })
    // Keep the selection pointing at something real.
    const { connSelectedId } = get()
    if (connSelectedId != null && !connections.some((c) => c.id === connSelectedId)) {
      await get().selectConnection(connections[0]?.id ?? null)
    } else if (connSelectedId == null && connections.length > 0) {
      await get().selectConnection(connections[0].id)
    }
  },
  refreshConnQueries: async () => set({ connQueries: await ipc.connQueriesList() }),
  selectConnection: async (id) => {
    set({ connSelectedId: id, connResult: null })
    if (id != null) await get().refreshConnQueries()
  },
  setConnSql: (connSql) => set({ connSql }),
  runConnQuery: async () => {
    const { connSelectedId, connSql, connRunning } = get()
    if (connSelectedId == null || !connSql.trim() || connRunning) return
    set({ connRunning: true })
    try {
      const connResult = await ipc.connRun(connSelectedId, connSql)
      // A failed query still tells us the connection is unreachable vs merely
      // wrong, so only a transport-level failure flips the status dot.
      set((st) => ({
        connResult,
        connStatus: connResult.missing_tool
          ? { ...st.connStatus, [connSelectedId]: 'bad' }
          : st.connStatus,
      }))
    } catch (e) {
      set({
        connResult: {
          columns: [], rows: [], row_count: 0, truncated: false, ms: 0,
          error: String(e), missing_tool: '',
        },
      })
    } finally {
      set({ connRunning: false })
    }
  },
  testConnection: async (id) => {
    set((st) => ({ connStatus: { ...st.connStatus, [id]: 'testing' } }))
    try {
      const r = await ipc.connTest(id)
      set((st) => ({ connStatus: { ...st.connStatus, [id]: r.error ? 'bad' : 'ok' } }))
      if (r.error) set({ connResult: r })
    } catch {
      set((st) => ({ connStatus: { ...st.connStatus, [id]: 'bad' } }))
    }
  },
  openConnEditor: (connEditing) => set({ connEditing }),
  closeConnEditor: () => set({ connEditing: null }),

  machinePkgs: [],
  machineWinget: [],
  machineScoop: [],
  machineAvail: { winget: true, scoop: true },
  machineLoading: false,
  machineLoadedAt: 0,

  loadMachine: async (seed, force = false) => {
    if (get().machineLoading) return
    if (get().machineLoadedAt > 0 && !force) return
    set({ machineLoading: true })
    try {
      // Seeding is INSERT OR IGNORE, so it also picks up newly-shipped
      // packages on an existing install.
      await ipc.machinePackagesSeed(seed).catch(() => 0)
      await get().refreshMachinePkgs()
      const s = await ipc.machineStatus()
      set({
        machineWinget: s.winget.map((x) => x.toLowerCase()),
        machineScoop: s.scoop.map((x) => x.toLowerCase()),
        machineAvail: { winget: s.winget_available, scoop: s.scoop_available },
        machineLoadedAt: Date.now(),
      })
    } catch (e) {
      console.error('machine status failed', e)
      // Mark it loaded anyway: a failed probe shouldn't re-run the slow path
      // on every remount. Refresh is one click away.
      set({ machineLoadedAt: Date.now() })
    } finally {
      set({ machineLoading: false })
    }
  },
  refreshMachinePkgs: async () => {
    try {
      set({ machinePkgs: await ipc.machinePackagesList() })
    } catch (e) {
      console.error(e)
    }
  },

  setupPrompt: null,
  installHint: null,
  requestStartService: async (svc) => {
    const { nodes } = get()
    const dir = serviceDir(nodes, svc)
    // No folder to inspect → just start.
    if (!dir) return void (await ipc.svcStart(svc.id))
    try {
      const setup = await ipc.detectProjectSetup(dir)
      if (setup.ready) {
        await ipc.svcStart(svc.id)
      } else {
        set({ setupPrompt: { svc, setup, dir } })
      }
    } catch {
      await ipc.svcStart(svc.id)
    }
  },
  dismissSetup: () => set({ setupPrompt: null }),
  setInstallHint: (t) => set({ installHint: t }),

  setSelectedNode: (id) => set({ selectedNodeId: id }),
  setActiveWorkspace: (id) => {
    persistActiveWs(id)
    // Switching workspace clears any selection from the previous one.
    // The solution scope belongs to the workspace we are leaving — a solution
    // id from another workspace would scope the tree to nothing.
    set({ activeWorkspaceId: id, selectedNodeId: null, activeSolutionId: null })
    // ...and takes you there. Most rail destinations — the Assistant, Machine,
    // Stash, Settings — are global, so a workspace tab clicked from one of them
    // would otherwise change nothing you can see, which reads as a dead click.
    // Going to Projects makes the tab mean the same thing from everywhere.
    //
    // Cheap to undo: the rail remembers where you were, and nothing you were
    // looking at is lost by leaving it.
    localStorage.setItem(RAIL_KEY, 'projects')
    set({ railView: 'projects' })
  },
  setActiveSolution: (id) => set({ activeSolutionId: id, selectedNodeId: null }),
  createSolution: async (name) => {
    const { activeWorkspaceId, refreshTree } = get()
    if (activeWorkspaceId == null) return null
    const created = await ipc.vaultCreate(activeWorkspaceId, name)
    await refreshTree()
    return created
  },
  touchRecent: (id) => {
    // Newest first, no duplicates, and a bounded tail — the list is a jump
    // list, not a history.
    const next = [id, ...get().recent.filter((x) => x !== id)].slice(0, 20)
    try {
      localStorage.setItem(RECENT_KEY, JSON.stringify(next))
    } catch {
      // A blocked localStorage is not worth failing a click over.
    }
    set({ recent: next })
  },
  setRecentLimit: async (n) => {
    const v = Math.max(0, Math.min(10, Math.round(n)))
    await ipc.settingSet(RECENT_LIMIT_KEY, String(v))
    set({ recentLimit: v })
  },
  refreshLabels: async () => {
    const raw = await ipc.settingGet(LABELS_KEY)
    const list = (raw ?? DEFAULT_LABELS.join('\n'))
      .split(/[\n,]/)
      .map((s) => s.trim())
      .filter(Boolean)
    // An unset setting reads back null, and Number(null) is 0 — which would
    // have hidden the Recent list entirely on a machine that never set it.
    const rawLimit = await ipc.settingGet(RECENT_LIMIT_KEY)
    const lim = rawLimit === null || rawLimit.trim() === '' ? 3 : Number(rawLimit)
    set({ labels: list, recentLimit: Number.isFinite(lim) && lim >= 0 ? lim : 3 })
  },
  saveLabels: async (list) => {
    const clean = [...new Set(list.map((s) => s.trim()).filter(Boolean))]
    await ipc.settingSet(LABELS_KEY, clean.join('\n'))
    set({ labels: clean })
  },
  setHotkey: (h) => set({ hotkey: h }),
  setTheme: async (t) => {
    set({ theme: t })
    document.documentElement.dataset.theme = t
    await ipc.settingSet('app_theme', t)
  },
  setRailView: (v) => {
    v = migratePluginDestination(v) as RailView
    if (v === 'sessions' || v === 'activity') { get().setTeamTab(v === 'sessions' ? 'runs' : 'history'); return }
    localStorage.setItem(RAIL_KEY, v)
    set({ railView: v })
    // Opening the Inbox used to mark everything read, which is why one glance
    // could bury a failure you had not looked at. Reading is now per row, and
    // done on purpose; all this does is put the toast away.
    if (v === 'inbox') set({ toast: null })
  },
  openSheet: (s) => set({ sheet: s }),
  closeSheet: () => set({ sheet: null }),
  showBottom: (tab) => {
    localStorage.setItem('devdeck.bottom.tab', tab)
    localStorage.setItem('devdeck.bottom.collapsed', '0')
    set({ bottomTab: tab, bottomCollapsed: false })
  },
  setBottomTab: (tab) => {
    localStorage.setItem('devdeck.bottom.tab', tab)
    set({ bottomTab: tab })
  },
  setBottomCollapsed: (collapsed) => {
    localStorage.setItem('devdeck.bottom.collapsed', collapsed ? '1' : '0')
    set({ bottomCollapsed: collapsed })
  },
  focusServiceLogs: (serviceId) =>
    set((st) => ({ logFocus: { serviceId, n: (st.logFocus?.n ?? 0) + 1 } })),
  searchLogs: (term) => {
    get().showBottom('logs')
    set((st) => ({ logFocus: { serviceId: 'all', search: term, n: (st.logFocus?.n ?? 0) + 1 } }))
  },

  // ---- mail ----

  refreshMail: async () => {
    // Replies come back in whatever order the database gets to them. Only the
    // newest request may fill the list, or a slow answer for the mailbox you
    // left lands on top of the one you opened.
    const request = ++mailRequest
    const query = get().mailQuery
    // The numbers beside the folders arrive when they arrive. The mail does
    // not wait for them.
    const countRequest = ++mailCountRequest
    void ipc.mailCounts().then(
      (mailCounts) => {
        if (countRequest === mailCountRequest) set({ mailCounts })
      },
      (e: unknown) => console.error('devdeck: could not count the mail', e),
    )
    let mailMessages: MailMessage[]
    try {
      mailMessages = await ipc.mailList(query)
    } catch (e) {
      // Not an empty mailbox: one that could not be read.
      if (request === mailRequest) {
        set({ mailLoading: false, mailError: e instanceof Error ? e.message : String(e) })
      }
      return
    }
    if (request !== mailRequest) return
    // Searches are left out: there is no end of them, and nobody returns to one.
    if (!query.search) mailSeen.set(mailKey(query), mailMessages)
    set({ mailMessages, mailLoading: false })
    // Keep the selection on something that is still in the list.
    const { mailSelectedId } = get()
    if (mailSelectedId != null && !mailMessages.some((m) => m.id === mailSelectedId)) {
      await get().selectMailMessage(mailMessages[0]?.id ?? null)
    } else if (mailSelectedId == null && mailMessages.length > 0) {
      await get().selectMailMessage(mailMessages[0].id)
    }
  },

  refreshMailAccounts: async () => set({ mailAccounts: await ipc.mailAccountsList() }),

  refreshMailContacts: async () => {
    // Scoped by the account picked in the sidebar, the same filter the message
    // list uses. One address book across every mailbox put family and
    // suppliers in a single list.
    const mailContacts = await ipc.mailContactsList(get().mailQuery.account_id)
    set({ mailContacts })
    // Keep the selection on somebody still in the list: filtering to an
    // account can take the selected person out of it.
    const { mailContactSelectedId } = get()
    if (mailContactSelectedId == null || !mailContacts.some((c) => c.id === mailContactSelectedId)) {
      set({ mailContactSelectedId: mailContacts[0]?.id ?? null })
    }
  },

  setMailQuery: async (patch) => {
    set((st) => {
      const mailQuery = { ...st.mailQuery, ...patch }
      // A different mailbox shows what it held last time, or says it is
      // loading if it has not been opened yet. Leaving the old mail up under
      // the new name reads as the click having done nothing.
      const moved = (['account_id', 'group', 'label'] as const).some(
        (key) => mailQuery[key] !== st.mailQuery[key],
      )
      if (!moved) return { mailQuery }
      const seen = mailSeen.get(mailKey(mailQuery))
      return { mailQuery, mailMessages: seen ?? [], mailLoading: !seen }
    })
    // The account filters both lists, so changing it refreshes the address
    // book as well as the mail -- or Contacts would keep showing the account
    // you just left.
    if ('account_id' in patch) {
      await Promise.all([get().refreshMail(), get().refreshMailContacts()])
    } else {
      await get().refreshMail()
    }
  },

  selectMailMessage: async (id) => {
    set({ mailSelectedId: id, mailBody: null, mailNotes: [] })
    if (id == null) return
    const msg = get().mailMessages.find((m) => m.id === id)
    // Opening a message reads it — locally only; the server copy is left
    // alone so DevDeck does not surprise you on your phone.
    if (msg?.unread) {
      await ipc.mailMarkRead(id, true)
      set((st) => ({
        mailMessages: st.mailMessages.map((m) => (m.id === id ? { ...m, unread: false } : m)),
      }))
      set({ mailCounts: await ipc.mailCounts() })
    }
    const [body, notes] = await Promise.all([
      ipc.mailBody(id),
      msg ? ipc.mailAssistantList(msg.thread_key) : Promise.resolve([]),
    ])
    // A slower fetch for a message you already clicked away from must not
    // overwrite the one you are looking at now.
    if (get().mailSelectedId !== id) return
    set({ mailBody: body, mailNotes: notes })
  },

  refreshMailLabels: async () => {
    try {
      set({ mailLabels: await ipc.mailLabels(0) })
    } catch {
      // A label list that cannot be read is a sidebar section that stays
      // empty. Not worth an error banner over the mail itself.
      set({ mailLabels: [] })
    }
  },

  openMailLabel: async (label) => {
    if (!label) {
      await get().setMailQuery({ label: null, group: 'inbox' })
      return
    }
    // Filter first so the click feels instant, then fetch. Opening a label we
    // have never opened is a network round trip; opening one we have is free.
    await get().setMailQuery({ label: label.remote })
    if (label.synced_at === 0) {
      mailSyncs++
      set({ mailSyncing: true })
      try {
        await ipc.mailSyncLabel(label.id)
      } catch (e) {
        set({ mailError: e instanceof Error ? e.message : String(e) })
      } finally {
        mailSyncs = Math.max(0, mailSyncs - 1)
        set({ mailSyncing: mailSyncs > 0 })
        await get().refreshMail()
        await get().refreshMailLabels()
      }
    }
  },

  clearMailError: () => set({ mailError: '' }),

  ingestMailSync: (p) => {
    const live = useLive.getState()
    if (p.results) live.setMailSyncResults(p.results)
    // The end of one sync says nothing about where another one has got to.
    if (!p.running) live.setMailSync(null)
    else if (!p.results) live.setMailSync(p)
    // The backend's word on whether anything is still running outranks the
    // calls counted here: a reload orphans a call's callback, and a spinner
    // waiting on that promise would never stop.
    if (!p.running) mailSyncs = 0
    if (get().mailSyncing !== p.running) set({ mailSyncing: p.running })
  },

  syncMail: async (accountId = 0) => {
    mailSyncs++
    useLive.getState().setMailSyncResults(null)
    set({ mailSyncing: true, mailError: '' })
    try {
      await ipc.mailSync(accountId)
      await get().refreshMail()
      await get().refreshMailAccounts()
      await get().refreshMailContacts()
      await get().refreshMailLabels()
    } catch (e) {
      // Failure honesty: never let a failed sync look like an empty inbox. The
      // sync's own result already names each account that failed and why, so
      // this is for a call that died without giving one.
      if (!useLive.getState().mailSyncResults?.some((r) => r.error)) {
        set({ mailError: e instanceof Error ? e.message : String(e) })
      }
    } finally {
      mailSyncs = Math.max(0, mailSyncs - 1)
      // Normally already cleared by the backend's last report; this covers a
      // sync that died before sending one.
      if (mailSyncs === 0) useLive.getState().setMailSync(null)
      set({ mailSyncing: mailSyncs > 0 })
    }
  },

  toggleMailFlag: async (id) => {
    const msg = get().mailMessages.find((m) => m.id === id)
    if (!msg) return
    const flagged = !msg.flagged
    await ipc.mailSetFlag(id, flagged)
    set((st) => ({
      mailMessages: st.mailMessages.map((m) => (m.id === id ? { ...m, flagged } : m)),
    }))
    set({ mailCounts: await ipc.mailCounts() })
  },

  archiveMailMessage: async (id) => {
    await ipc.mailArchive(id)
    await get().refreshMail()
  },

  deleteMailMessage: async (id) => {
    await ipc.mailDelete(id)
    await get().refreshMail()
  },

  openMailAccountEditor: (id) => set({ mailAccountEditing: id }),

  openCompose: (draft) => {
    const accounts = get().mailAccounts
    const fallback = accounts.find((a) => a.is_default) ?? accounts[0]
    set({
      mailCompose: {
        account_id: fallback?.id ?? 0,
        to: '',
        cc: '',
        subject: '',
        body: '',
        in_reply_to: '',
        attachments: [],
        showCc: false,
        sending: false,
        error: '',
        ...draft,
      },
    })
  },

  closeCompose: () => set({ mailCompose: null }),

  updateCompose: (patch) =>
    set((st) => (st.mailCompose ? { mailCompose: { ...st.mailCompose, ...patch } } : {})),

  sendCompose: async () => {
    const draft = get().mailCompose
    if (!draft) return
    set({ mailCompose: { ...draft, sending: true, error: '' } })
    try {
      await ipc.mailSend({
        account_id: draft.account_id,
        to: draft.to,
        cc: draft.cc,
        subject: draft.subject,
        body: draft.body,
        in_reply_to: draft.in_reply_to,
        attachments: draft.attachments,
      })
      set({ mailCompose: null })
      await get().refreshMail()
    } catch (e) {
      // The draft stays open with its text intact — losing what you wrote
      // because the server said no is unforgivable.
      set((st) => ({
        mailCompose: st.mailCompose
          ? { ...st.mailCompose, sending: false, error: e instanceof Error ? e.message : String(e) }
          : null,
      }))
    }
  },

  replyToSelected: () => {
    const { mailMessages, mailSelectedId, mailAccounts } = get()
    const msg = mailMessages.find((m) => m.id === mailSelectedId)
    if (!msg) return
    // Reply from the address it arrived at, whatever the default is: a reply
    // that silently changes your address splits the thread across two inboxes.
    const account =
      mailAccounts.find((a) => a.id === msg.account_id) ??
      mailAccounts.find((a) => a.is_default) ??
      mailAccounts[0]
    get().openCompose({
      account_id: account?.id ?? 0,
      to: msg.from_addr,
      subject: /^re:/i.test(msg.subject) ? msg.subject : `Re: ${msg.subject}`,
      in_reply_to: msg.message_id,
    })
  },

  selectContact: (id) => set({ mailContactSelectedId: id }),

  saveContact: async (def) => {
    const id = await ipc.mailContactSave(def)
    await get().refreshMailContacts()
    set({ mailContactSelectedId: id })
  },

  linkContact: async (id, nodeId) => {
    await ipc.mailContactLink(id, nodeId)
    await get().refreshMailContacts()
    await get().refreshMail()
  },

  setMailPane: (p) => set({ mailPane: p }),

  openContactMessage: async (msg) => {
    const folders: Record<string, MailQuery['group']> = {
      INBOX: 'inbox',
      Sent: 'sent',
      Drafts: 'drafts',
      Archive: 'archive',
    }
    const group = folders[msg.mailbox]
    set({ mailPane: 'mail' })
    // An account filter stays only if the message is in that account.
    // Otherwise it moves to the message's own account, rather than opening
    // mail that the list around it says is not there.
    const account = get().mailQuery.account_id
    await get().setMailQuery({
      ...(group ? { group, label: null } : { label: msg.mailbox }),
      chip: 'all',
      search: '',
      ...(account != null && account !== msg.account_id ? { account_id: msg.account_id } : {}),
    })
    // An old message can sit beyond the list's first page. Put it at the top
    // rather than select something the list cannot show.
    if (!get().mailMessages.some((m) => m.id === msg.id)) {
      set((st) => ({ mailMessages: [msg, ...st.mailMessages] }))
    }
    await get().selectMailMessage(msg.id)
  },

  setAssistantStatus: async (id, status) => {
    await ipc.mailAssistantStatus(id, status)
    set((st) => ({
      mailNotes: st.mailNotes.map((n) => (n.id === id ? { ...n, status } : n)),
    }))
  },
}))
