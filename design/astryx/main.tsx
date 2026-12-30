import React, { useState, useEffect, useMemo } from 'react'
import { createRoot } from 'react-dom/client'
import { Theme } from '@astryxdesign/core/theme'
import { neutralTheme } from '@astryxdesign/theme-neutral/built'
import {
  House,
  CalendarClock,
  MessageSquare,
  Inbox,
  Folder,
  Mail,
  Calendar,
  GitBranch,
  Bot,
  Puzzle,
  Database,
  Play,
  Monitor,
  Clipboard,
  Globe,
  ChartNoAxesColumn,
  Settings,
  Search,
  ChevronDown,
  ChevronRight,
  Moon,
  Sun,
  PanelLeft,
  Command,
  X,
  Layers,
  CircleCheck,
  ArrowUpRight,
  PanelBottom,
  Terminal,
  Bell,
} from 'lucide-react'
import {
  pages,
  groups,
  tasks as initialTasks,
  initialEnabled,
  type PageId,
  type Task,
} from './model'
import { Button, Badge } from './ui'
import { View } from './views'
import './style.css'

const icons: Record<string, React.ElementType> = {
  today: House,
  team: CalendarClock,
  chat: MessageSquare,
  projects: Folder,
  inbox: Inbox,
  mail: Mail,
  calendar: Calendar,
  github: GitBranch,
  workers: Bot,
  connectors: Puzzle,
  connections: Database,
  home: Play,
  machine: Monitor,
  stash: Clipboard,
  community: Globe,
  analytics: ChartNoAxesColumn,
  settings: Settings,
}
function App() {
  const [mode, setMode] = useState<'light' | 'dark'>(() =>
    localStorage.getItem('devdeck-astryx-mode') === 'light' ? 'light' : 'dark',
  )
  const [page, setPage] = useState<PageId>(() => {
    const hash = location.hash.slice(1)
    return pages.some((p) => p.route === hash) ? (hash as PageId) : 'today'
  })
  const [tasks, setTasks] = useState(initialTasks)
  const [enabled, setEnabled] = useState(initialEnabled)
  const [menuVisible, setMenuVisible] = useState<Record<string, boolean>>({
    ...initialEnabled,
  })
  const [workspace, setWorkspace] = useState('DevDeck')
  const [searchOpen, setSearchOpen] = useState(false),
    [query, setQuery] = useState('')
  const [collapsed, setCollapsed] = useState(false),
    [toolsOpen, setToolsOpen] = useState(true),
    [bottom, setBottom] = useState(false)
  const [toast, setToast] = useState(''),
    [selectedTask, setSelectedTask] = useState<string | null>(null),
    [settingsTab, setSettingsTab] = useState('General')
  const selected = pages.find((p) => p.route === page) ?? pages[0]
  const changeMenu = (id: string, value: boolean) => {
    setMenuVisible((prev) => ({ ...prev, [id]: value }))
    setToast(
      value ? 'Shown in navigation' : 'Hidden from navigation; still enabled',
    )
  }
  const count = tasks.filter((t) => t.state === 'Review').length
  const go = (id: PageId) => {
    if (id !== 'settings' && !enabled[pages.find((p) => p.route === id)!.id]) {
      setToast('Enable this feature in Settings > Plugins first')
      return
    }
    setPage(id)
    location.hash = id
    setSearchOpen(false)
    setQuery('')
  }
  const notify = (message: string) => setToast(message)
  const updateTask = (id: string, state: Task['state']) => {
    setTasks((prev) => prev.map((t) => (t.id === id ? { ...t, state } : t)))
    notify('Preview updated: ' + state)
  }
  const addTask = (title: string) => {
    setTasks((prev) => [
      ...prev,
      {
        id: 'DD-' + (60 + prev.length),
        title,
        project: 'DevDeck',
        owner: 'Unassigned',
        state: 'Queued',
        detail: 'New synthetic task for design review.',
        time: 'Just now',
      },
    ])
    notify('Preview task created')
  }
  const toggle = (id: string, value: boolean) => {
    setEnabled((prev) => ({ ...prev, [id]: value }))
    if (!value && selected.id === id) go('settings')
    notify(value ? 'Plugin enabled in preview' : 'Plugin disabled in preview')
  }
  useEffect(() => {
    localStorage.setItem('devdeck-astryx-mode', mode)
  }, [mode])
  useEffect(() => {
    if (!toast) return
    const t = window.setTimeout(() => setToast(''), 2500)
    return () => clearTimeout(t)
  }, [toast])
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault()
        setSearchOpen((v) => !v)
      }
      if (e.key === 'Escape') {
        setSearchOpen(false)
        setToast('')
      }
    }
    window.addEventListener('keydown', key)
    return () => window.removeEventListener('keydown', key)
  }, [])
  useEffect(() => {
    const handler = () => {
      const id = location.hash.slice(1) as PageId
      if (
        pages.some((p) => p.route === id) &&
        (id === 'settings' || enabled[pages.find((p) => p.route === id)!.id])
      )
        setPage(id)
    }
    window.addEventListener('hashchange', handler)
    return () => window.removeEventListener('hashchange', handler)
  }, [enabled])
  const matches = useMemo(
    () =>
      pages.filter(
        (p) =>
          (p.route === 'settings' || enabled[p.id]) &&
          (p.title + ' ' + p.description)
            .toLowerCase()
            .includes(query.toLowerCase()),
      ),
    [query, enabled],
  )
  const nav = (id: PageId) => {
    const p = pages.find((p) => p.route === id)!
    if (id !== 'settings' && (!enabled[p.id] || !menuVisible[p.id])) return null
    const Icon = icons[id] || Layers
    return (
      <button
        key={id}
        title={p.title}
        aria-label={p.title}
        aria-current={page === id ? 'page' : undefined}
        className={'nav-item ' + (page === id ? 'active' : '')}
        onClick={() => go(id)}
      >
        <Icon size={17} />
        <span>{p.title}</span>
        {id === 'inbox' && count > 0 && <b className="nav-count">{count}</b>}
      </button>
    )
  }
  return (
    <Theme theme={neutralTheme} mode={mode}>
      <div className={'deck ' + mode + (collapsed ? ' slim' : '')}>
        <aside className="rail">
          <div className="brand">
            <div className="brandmark">
              <Layers size={22} />
            </div>
            <div className="brandtext">
              <strong>DevDeck</strong>
              <small>Workspace</small>
            </div>
            <button
              className="icon-button rail-collapse"
              aria-label={
                collapsed ? 'Expand navigation' : 'Collapse navigation'
              }
              onClick={() => setCollapsed((v) => !v)}
            >
              <PanelLeft size={16} />
            </button>
          </div>
          <button className="global-search" onClick={() => setSearchOpen(true)}>
            <Search size={17} />
            <span>Find anything</span>
            <kbd>Ctrl K</kbd>
          </button>
          <nav aria-label="Primary navigation">
            {groups.map((g) => (
              <section className="nav-group" key={g.label}>
                {g.label === 'Build & manage' ? (
                  <button
                    className="group-label group-toggle"
                    onClick={() => setToolsOpen((v) => !v)}
                    aria-expanded={toolsOpen}
                  >
                    {!collapsed && g.label}
                    {toolsOpen ? (
                      <ChevronDown size={13} />
                    ) : (
                      <ChevronRight size={13} />
                    )}
                  </button>
                ) : (
                  <p className="group-label">{g.label}</p>
                )}
                {(g.label !== 'Build & manage' || toolsOpen) && g.ids.map(nav)}
              </section>
            ))}
          </nav>
          <div className="rail-bottom">
            {nav('settings')}
            <div className="profile">
              <div className="avatar">D</div>
              <div className="profile-copy">
                <strong>Local workspace</strong>
                <small>Design preview</small>
              </div>
              <div className="online-dot" />
            </div>
          </div>
        </aside>
        <div className="app">
          <header className="topbar">
            <div className="crumb">
              <span>Workspace</span>
              <ChevronRight size={14} />
              <strong>{selected.title}</strong>
            </div>
            <div className="topbar-actions">
              <span className="preview-label">
                <span className="online-dot" /> Preview · synthetic data
              </span>
              <button
                className="icon-button"
                aria-label={
                  mode === 'dark'
                    ? 'Switch to light mode'
                    : 'Switch to dark mode'
                }
                onClick={() =>
                  setMode((v) => (v === 'dark' ? 'light' : 'dark'))
                }
              >
                {mode === 'dark' ? <Sun size={18} /> : <Moon size={18} />}
              </button>
              <button
                className="icon-button"
                aria-label="Open Inbox"
                onClick={() => go('inbox')}
                disabled={!enabled['devdeck.inbox']}
              >
                <Bell size={18} />
                {count > 0 && <i className="notification-dot" />}
              </button>
            </div>
          </header>
          <main id="content" className="surface" key={page}>
            <View
              page={page}
              tasks={tasks}
              go={go}
              updateTask={updateTask}
              addTask={addTask}
              enabled={enabled}
              toggle={toggle}
              menuVisible={menuVisible}
              changeMenu={changeMenu}
              workspace={workspace}
              setWorkspace={setWorkspace}
              notify={notify}
              mode={mode}
              setMode={setMode}
              selectedTask={selectedTask}
              setSelectedTask={setSelectedTask}
              settingsTab={settingsTab}
              setSettingsTab={setSettingsTab}
            />
          </main>
          {bottom && (
            <section className="bottom-console">
              <div className="list-toolbar">
                <strong>Local process log</strong>
                <small>Read-only example</small>
                <button
                  className="icon-button"
                  aria-label="Close console"
                  onClick={() => setBottom(false)}
                >
                  <X size={16} />
                </button>
              </div>
              <pre>
                10:12:01 plugin host · ready{'\n'}10:12:02 preview registry · 16
                features{'\n'}10:12:03 lifecycle check · passed
              </pre>
            </section>
          )}
          <footer className="statusbar">
            <span>
              <CircleCheck size={13} /> Preview ready
            </span>
            <button onClick={() => setBottom((v) => !v)} aria-expanded={bottom}>
              <Terminal size={14} /> Logs <PanelBottom size={13} />
            </button>
            <span className="status-right">
              Astryx 0.7.36 · no live connections
            </span>
          </footer>
        </div>
        {searchOpen && (
          <div className="modal-backdrop" onClick={() => setSearchOpen(false)}>
            <section
              className="command"
              role="dialog"
              aria-label="Find a page"
              onClick={(e) => e.stopPropagation()}
            >
              <label className="command-input">
                <Search size={21} />
                <input
                  autoFocus
                  placeholder="Jump to a page…"
                  value={query}
                  onChange={(e) => setQuery(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter' && matches[0])
                      go(matches[0].route as PageId)
                  }}
                />
                <button
                  className="icon-button"
                  aria-label="Close search"
                  onClick={() => setSearchOpen(false)}
                >
                  <X size={18} />
                </button>
              </label>
              <div className="command-results">
                {matches.map((p) => {
                  const Icon = icons[p.route] || Layers
                  return (
                    <button key={p.id} onClick={() => go(p.route as PageId)}>
                      <Icon size={18} />
                      <div>
                        <strong>{p.title}</strong>
                        <small>{p.description}</small>
                      </div>
                      <ArrowUpRight size={15} />
                    </button>
                  )
                })}
                {!matches.length && <p className="empty">No matching pages.</p>}
              </div>
            </section>
          </div>
        )}
        {toast && (
          <div role="status" className="toast">
            <CircleCheck size={18} />
            {toast}
            <button
              className="icon-button"
              aria-label="Dismiss notification"
              onClick={() => setToast('')}
            >
              <X size={15} />
            </button>
          </div>
        )}
      </div>
    </Theme>
  )
}
createRoot(document.getElementById('root')!).render(<App />)
