// The document surface: terminals, space pages, and project setup, built on
// dockview so real documents can be split, tabbed and floated. Navigation
// (Explorer, Home, Machine, Settings) lives in the fixed shell around this —
// only documents get dock tabs.

import {
  DockviewReact,
  themeDark,
  type DockviewReadyEvent,
  type IDockviewPanelProps,
} from 'dockview-react'
import { NodeConfigPage } from './components/editors/NodeConfigPage'
import { NodeSetupPage } from './components/editors/NodeSetupPage'
import { SpaceDetailPage } from './components/SpaceDetailPage'
import { BotPage } from './components/bot/BotPage'
import { RunPanel } from './components/workers/RunPage'
import { CAPTURE_BOT, CAPTURE_RUN } from './lib/devCapture'
import { openBot, openRun } from './lib/dock'
import { ServiceDetailPage } from './components/ServiceDetailPage'
import { TerminalView } from './components/TerminalView'
import { TerminalTab } from './components/TerminalTab'
import { useEffect, useRef, useState } from 'react'
import { buildDefaultLayout, setDockApi } from './lib/dock'
import { FeatureGate } from './plugins/PluginSurface'
import * as ipc from './lib/ipc'
import { useApp } from './store'
import { openTerminal } from './lib/runner'
import { resolveDir } from './lib/tree'
import { loadExampleWorkspace } from './lib/example'
import { Icon } from './lib/icons'

// v2: the shell restructure moved navigation out of the dock — old autosaves
// reference panels that no longer exist, so they get a fresh key.
const AUTOSAVE = '__autosave_v2__'

function Welcome() {
  const shells = useApp((s) => s.shells)
  const nodes = useApp((s) => s.nodes)
  const selectedNode = useApp((s) => s.selectedNode)
  const node = selectedNode()
  const dir = resolveDir(nodes, node)
  const [hasExample, setHasExample] = useState(true)
  const [loading, setLoading] = useState(false)

  useEffect(() => {
    void ipc.exampleExists().then(setHasExample).catch(() => setHasExample(true))
  }, [nodes])

  const loadExample = async () => {
    setLoading(true)
    try {
      await loadExampleWorkspace()
    } catch (e) {
      alert(String(e))
    } finally {
      setLoading(false)
    }
  }

  return (
    <div className="flex h-full items-center justify-center bg-page p-6">
      <div className="max-w-md space-y-4 text-center">
        <div className="text-2xl font-semibold text-ink">
          <span className="text-indigo-400">❯_</span> DevDeck
        </div>
        <p className="text-[13px] leading-6 text-muted">
          Your local development command center. Pick a project or folder in
          the Explorer, then open terminals, start services, and watch logs —
          all in one place.
        </p>

        {!hasExample && (
          <div className="rounded-xl border border-indigo-500/30 bg-indigo-500/[0.07] p-4">
            <div className="text-[13px] font-medium text-ink">New here?</div>
            <p className="mt-1 text-[12px] leading-5 text-muted">
              Load an example workspace — a small demo project with a real web
              server and a background worker you can actually start, watch, and
              open in your browser.
            </p>
            <button className="btn-primary mt-3 inline-flex items-center gap-1.5 text-[12px]" disabled={loading} onClick={() => void loadExample()}>
              {loading ? 'Setting up…' : <><Icon name="example" size={13} /> Load example workspace</>}
            </button>
            <p className="mt-2 text-[10.5px] text-faint">
              creates a small folder in your user directory · removable any time
            </p>
          </div>
        )}

        <div className="flex flex-wrap justify-center gap-2">
          {shells.map((s) => (
            <button
              key={s.command}
              className="btn-primary inline-flex items-center gap-1.5 text-[12px]"
              onClick={() => void openTerminal(s.command, dir || undefined)}
            >
              <Icon name="terminal" size={13} /> {s.name}
            </button>
          ))}
        </div>
        {dir && (
          <p className="text-[11px] text-faint">
            terminals open in <span className="text-dim">{dir}</span>
          </p>
        )}
      </div>
    </div>
  )
}

import { NodePage } from './components/node/NodePage'
import { AssistantThread } from './components/thread/AssistantThread'
import { LearnRunPage } from './components/LearnRunPage'
import { LifePage } from './components/LifePage'
import {
  AssistantPanel,
  ContextPanel,
  GitPanel,
  FeaturesPanel,
} from './components/aiw/ProjectPanels'
import { FileViewer } from './components/FileViewer'

const components = {
  'node-setup': (props: IDockviewPanelProps<{ id: number }>) => <NodeSetupPage {...props} />,
  'node-config': (props: IDockviewPanelProps<{ id: number }>) => <NodeConfigPage {...props} />,
  'node-thread': (props: IDockviewPanelProps<{ id: number }>) => <FeatureGate pluginId="devdeck.work"><NodePage {...props} /></FeatureGate>,
  'assistant-thread': () => <FeatureGate pluginId="devdeck.chat"><AssistantThread /></FeatureGate>,
  // The learn run is a document, not a sheet: it has steps, it survives a
  // reload mid-decision, and you want it beside the mail it is reading.
  'mail-learn': () => <FeatureGate pluginId="devdeck.mail"><LearnRunPage /></FeatureGate>,
  // Your life: the people, from the personal store. A document, so it can
  // sit beside Home while you fill both in.
  life: () => <FeatureGate pluginId="devdeck.today"><LifePage /></FeatureGate>,
  'space-detail': (props: IDockviewPanelProps<{ id: number }>) => <SpaceDetailPage {...props} />,
  'bot-detail': (props: IDockviewPanelProps<{ id: number; ask?: boolean; handle?: string }>) => <FeatureGate pluginId="devdeck.work"><BotPage {...props} /></FeatureGate>,
  // A run is watched, then decided on. Both happen in the same document.
  'run-detail': (props: IDockviewPanelProps<{ id: string }>) => <FeatureGate pluginId="devdeck.work"><RunPanel {...props} /></FeatureGate>,
  'service-detail': (props: IDockviewPanelProps<{ id: number }>) => <ServiceDetailPage {...props} />,
  file: (
    props: IDockviewPanelProps<{
      nodeId: number
      rel: string
      /// `whole` reads from the vault root and ignores the node.
      root: 'work' | 'vault' | 'whole'
    }>,
  ) => (
    <FileViewer nodeId={props.params.nodeId} rel={props.params.rel} root={props.params.root} />
  ),
  welcome: () => <Welcome />,
  terminal: (props: IDockviewPanelProps<{ ptyId: number }>) => (
    <TerminalView ptyId={props.params.ptyId} />
  ),
  // A project's AI views are documents like any other. Nothing swaps the
  // surface out any more; everything opens as a tab you can split and drag.
  'aiw-assistant': (props: IDockviewPanelProps) => <FeatureGate pluginId="devdeck.chat"><AssistantPanel {...props} /></FeatureGate>,
  'aiw-context': (props: IDockviewPanelProps) => <FeatureGate pluginId="devdeck.work"><ContextPanel {...props} /></FeatureGate>,
  'aiw-git': (props: IDockviewPanelProps) => <FeatureGate pluginId="devdeck.github"><GitPanel {...props} /></FeatureGate>,
  'aiw-features': (props: IDockviewPanelProps) => <FeatureGate pluginId="devdeck.work"><FeaturesPanel {...props} /></FeatureGate>,
}

// Custom tab headers. Only terminals use one (to confirm ending the
// session on close); everything else uses the default tab.
const tabComponents = {
  terminalTab: TerminalTab,
}

export function Dock() {
  const mounted = useRef(true)
  const cleanup = useRef<(() => void) | null>(null)
  useEffect(() => {
    mounted.current = true
    return () => { mounted.current = false; cleanup.current?.(); setDockApi(null) }
  }, [])
  const onReady = async (event: DockviewReadyEvent) => {
    setDockApi(event.api)

    // Restore the last session's layout, else build the default. A layout
    // from before the shell restructure references removed panels and fails
    // to parse — that error path lands on the default too.
    let restored = false
    try {
      const layouts = await ipc.layoutsList()
      if (!mounted.current) return
      const auto = layouts.find((l) => l.name === AUTOSAVE)
      if (auto) {
        event.api.fromJSON(JSON.parse(auto.data))
        restored = event.api.panels.length > 0
      }
    } catch {
      restored = false
    }
    if (!mounted.current) return
    if (!restored) buildDefaultLayout(event.api)

    // Dev-only: open one bot page straight away, so a screenshot can be taken
    // of a screen this session cannot click its way to. Inert when unset.
    if (CAPTURE_BOT) openBot(Number(CAPTURE_BOT), 'Bot')
    if (CAPTURE_RUN) openRun(CAPTURE_RUN, 'A run')

    // Autosave layout (debounced) so the workspace reopens as you left it.
    let timer: ReturnType<typeof setTimeout> | undefined
    const subscription = event.api.onDidLayoutChange(() => {
      clearTimeout(timer)
      timer = setTimeout(() => {
        void ipc.layoutSave(AUTOSAVE, JSON.stringify(event.api.toJSON()))
      }, 800)
    })
    cleanup.current = () => { clearTimeout(timer); subscription.dispose() }
  }

  return (
    <DockviewReact
      className="h-full w-full"
      theme={themeDark}
      components={components}
      tabComponents={tabComponents}
      onReady={(e: DockviewReadyEvent) => void onReady(e)}
    />
  )
}
