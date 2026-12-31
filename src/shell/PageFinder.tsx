import { useEffect, useRef, useState } from 'react'
import { Theme } from '@astryxdesign/core/theme'
import { Button } from '@astryxdesign/core/Button'
import { neutralTheme } from '@astryxdesign/theme-neutral/built'
import '@astryxdesign/core/astryx.css'
import '@astryxdesign/theme-neutral/theme.css'
import { usePlugins } from '../plugins/runtime'
import { pageDestination } from '../plugins/sdk'
import { useApp, type RailView } from '../store'
import { themeById } from '../lib/themes'
import { Icon, type IconName } from '../lib/icons'

type Destination = { id: RailView; title: string; icon: IconName; description: string; group: string }

/** A finder for actual navigable pages, not a second plugin registry or a
 * command executor. Hidden-but-enabled pages are discoverable; disabled
 * contributions never appear, and Settings always remains reachable. */
export function PageFinder({ expanded }: { expanded: boolean }) {
  const { pages, plugins: states } = usePlugins()
  const theme = useApp(s => s.theme)
  const current = useApp(s => s.railView)
  const setRailView = useApp(s => s.setRailView)
  const [query, setQuery] = useState('')
  const [selected, setSelected] = useState(0)
  const dialog = useRef<HTMLDialogElement>(null)
  const search = useRef<HTMLInputElement>(null)
  const trigger = useRef<HTMLButtonElement>(null)
  const entries: Destination[] = [
    ...pages.map(page => ({
      id: pageDestination(page), title: page.title, icon: page.icon,
      group: page.menu.group === 'primary' ? 'Workspace' : page.menu.group === 'shared' ? 'Connected' : 'Tools',
      description: states.find(state => state.manifest.id === page.pluginId)?.manifest.description ?? '',
    })),
    { id: 'settings', title: 'Settings', icon: 'settings', description: 'Appearance, preferences and plugin management.', group: 'App' },
  ]
  const term = query.trim().toLowerCase()
  const matches = entries.filter(page => (page.title + ' ' + page.description + ' ' + page.group).toLowerCase().includes(term)).sort((a,b) => Number(b.title.toLowerCase() === term) - Number(a.title.toLowerCase() === term))
  useEffect(() => {
    dialog.current?.querySelector('[data-selected="true"]')?.scrollIntoView({block:"nearest"})
  }, [selected])
  function open() {
    setQuery('')
    setSelected(0)
    if (!dialog.current?.open) dialog.current?.showModal()
    requestAnimationFrame(() => search.current?.focus())
  }
  function close() {
    dialog.current?.close()
  }
  function choose(page: Destination) {
    // Resolve against the current registry state: no implicit enabling or
    // capability call. The shell still runs its existing feature gates.
    if (page.id === 'settings' || entries.some(entry => entry.id === page.id)) {
      setRailView(page.id)
      close()
    }
  }
  useEffect(() => {
    function key(event: KeyboardEvent) {
      if (!(event.ctrlKey || event.metaKey) || event.key.toLowerCase() !== 'k' || event.altKey || event.shiftKey) return
      if (document.querySelector('dialog[open]') || (event.target instanceof HTMLElement && event.target.closest('input, textarea, [contenteditable=true], .xterm, .monaco-editor'))) return
      event.preventDefault()
      open()
    }
    window.addEventListener('keydown', key)
    return () => window.removeEventListener('keydown', key)
  }, [])
  return <div className="nav-finder">
    <Theme theme={neutralTheme} mode={themeById(theme).scheme}>
      <Button ref={trigger} label="Find pages" aria-label="Find pages" variant="secondary" size="md" icon={<Icon name="search" size={16}/>}
        isIconOnly={!expanded} endContent={expanded ? <kbd aria-hidden="true">Ctrl K</kbd> : undefined}
        className="nav-finder-trigger" onClick={open} />
    </Theme>
    <dialog ref={dialog} className="nav-finder-dialog" aria-label="Find a DevDeck page"
      onClose={() => trigger.current?.focus()}
      onClick={event => { if (event.target === dialog.current) close() }}
      onKeyDown={event => {
        if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
          event.preventDefault()
          if (matches.length) setSelected(i => (i + (event.key === 'ArrowDown' ? 1 : -1) + matches.length) % matches.length)
        } else if (event.key === 'Enter' && document.activeElement === search.current && matches[selected]) {
          event.preventDefault(); choose(matches[selected])
        }
      }}>
      <div className="nav-finder-content">
        <div className="nav-finder-search">
          <Icon name="search" size={22}/>
          <input ref={search} aria-label="Search DevDeck pages" placeholder="Find work, settings, mail..." value={query}
            onChange={event => { setQuery(event.target.value); setSelected(0) }} />
          <button type="button" aria-label="Close page finder" className="nav-finder-dismiss" onClick={close}><kbd>Esc</kbd></button>
        </div>
        <div className="nav-finder-results">
          <div className="nav-finder-caption">Navigate to a page</div>
          {matches.map((page,index) => <button key={page.id} type="button" data-selected={selected === index}
              aria-current={current === page.id ? 'page' : undefined} className="nav-finder-row" onClick={() => choose(page)}
              onMouseEnter={() => setSelected(index)}>
            <span className="nav-finder-icon"><Icon name={page.icon} size={19} /></span>
            <span className="nav-finder-copy"><strong>{page.title}</strong><small>{page.description}</small></span>
            <span className="nav-finder-group">{page.group}</span><Icon name="chevron-right" size={16}/>
          </button>)}
          {!matches.length && <p className="nav-finder-empty">No enabled pages match. Manage available features in Settings.</p>}
        </div>
        <footer><span>Up/down to select</span><span>Enter to open</span><span>Esc to close</span></footer>
      </div>
    </dialog>
  </div>
}