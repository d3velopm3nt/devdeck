import { useState } from 'react'
import {
  Activity,
  ArrowRight,
  Bot,
  Boxes,
  Clipboard,
  Code,
  Database,
  FileText,
  GitBranch,
  Globe,
  HardDrive,
  Monitor,
  Plus,
  Puzzle,
  RefreshCw,
  Search,
  Terminal,
} from 'lucide-react'
import {
  Button,
  Badge,
  Heading,
  Panel,
  Filter,
  Tabs,
  Empty,
  Row,
  Status,
} from './ui'
import { integrations, agents, repositories, services } from './model'
import type { Props } from './views'
type Resource = {
  name: string
  description: string
  state: string
  detail: string
}
type Config = {
  title: string
  sub: string
  label: string
  icon: React.ElementType
  rows: Resource[]
  action?: string
}
const make = (rows: string[][], detail: string): Resource[] =>
  rows.map(([name, description, state]) => ({
    name,
    description,
    state,
    detail,
  }))
const configs: Partial<Record<Props['page'], Config>> = {
  github: {
    title: 'GitHub',
    sub: 'Repository and pull request context. Work remains the task source of truth.',
    label: 'Repositories',
    icon: GitBranch,
    rows: make(
      repositories,
      'Inspect repository status and linked checks. No remote request is made from this preview.',
    ),
    action: 'Refresh preview',
  },
  workers: {
    title: 'Agents',
    sub: 'The reusable agent definitions available to your teams.',
    label: 'Agent directory',
    icon: Bot,
    rows: make(
      agents,
      'Define role, permissions and preferred provider here. Running assignments are tracked in Work.',
    ),
    action: 'Create agent',
  },
  connectors: {
    title: 'Integrations',
    sub: 'Connect services and review the capabilities granted to agents.',
    label: 'Connected services',
    icon: Puzzle,
    rows: make(
      integrations,
      'Check scope, granted folders or resources, and recent diagnostics. No credentials are loaded.',
    ),
    action: 'Add integration',
  },
  connections: {
    title: 'Databases',
    sub: 'Database connections and query history, separate from service integrations.',
    label: 'Database connections',
    icon: Database,
    rows: make(
      [
        ['Local SQLite', 'Development workspace', 'Ready'],
        ['Test PostgreSQL', 'Isolated test database', 'Disabled'],
        ['Sample SQL Server', 'Example connection', 'Disabled'],
      ],
      'Connection details and query history belong here. This design never connects to a database.',
    ),
    action: 'New connection',
  },
  home: {
    title: 'Operations',
    sub: 'Running services and jobs. Open the global log drawer for details.',
    label: 'Local services',
    icon: Activity,
    rows: make(
      services,
      'Inspect process health, resource use and logs. Start and stop actions are simulated.',
    ),
    action: 'Refresh health',
  },
  machine: {
    title: 'Machine',
    sub: 'Installed developer tools and environment readiness.',
    label: 'Development environment',
    icon: Monitor,
    rows: make(
      [
        ['Node.js', 'JavaScript runtime', 'Installed'],
        ['Git', 'Version control', 'Installed'],
        ['Rust', 'Native toolchain', 'Installed'],
        ['Docker', 'Container runtime', 'Ready'],
        ['Python', 'Script runtime', 'Review'],
      ],
      'Version and installation health are illustrative. Do not download or modify tools from this preview.',
    ),
    action: 'Check environment',
  },
  stash: {
    title: 'Stash',
    sub: 'A searchable collection of captured snippets and notes.',
    label: 'Captured items',
    icon: Clipboard,
    rows: make(
      [
        ['Release checklist', 'Note · Today', 'Ready'],
        ['Plugin package schema', 'Code · Yesterday', 'Ready'],
        ['Navigation reference', 'Link · 2 days ago', 'Ready'],
        ['Test command', 'Snippet · 3 days ago', 'Ready'],
      ],
      'Review the captured item here. No real clipboard history is read.',
    ),
    action: 'Add note',
  },
  community: {
    title: 'Explore',
    sub: 'Discover optional integrations and plugin packages. Installed plugins live in Settings.',
    label: 'Explore packages',
    icon: Globe,
    rows: make(
      [
        ['Focus Notes', 'Local note-taking example', 'Ready'],
        ['JSON inspector', 'Example developer tool', 'Ready'],
        ['Task timer', 'Example productivity plugin', 'Ready'],
      ],
      'Review package origin, capabilities and version before installation. All entries here are examples.',
    ),
    action: undefined,
  },
}
function ResourceView(p: Props) {
  const config = configs[p.page]!
  const [q, setQ] = useState(''),
    [selected, setSelected] = useState(config.rows[0]?.name),
    [status, setStatus] = useState<Record<string, string>>({}),
    [tab, setTab] = useState('Overview'),
    [created, setCreated] = useState<Resource[]>([]),
    [modal, setModal] = useState(false),
    [name, setName] = useState('')
  const rows = [...config.rows, ...created].filter((x) =>
    (x.name + ' ' + x.description).toLowerCase().includes(q.toLowerCase()),
  )
  const current = [...config.rows, ...created].find((x) => x.name === selected)
  const Icon = config.icon
  const create = config.action && /^(Create|Add|New)/.test(config.action)
  return (
    <div className="page">
      <Heading
        title={config.title}
        sub={config.sub}
        actions={
          config.action ? (
            <Button
              label={config.action}
              icon={create ? <Plus size={16} /> : <RefreshCw size={16} />}
              variant={create ? 'primary' : 'secondary'}
              onClick={() =>
                create
                  ? setModal(true)
                  : p.notify('Preview refreshed — no live connection')
              }
            />
          ) : (
            <Button
              label="Installed plugins"
              onClick={() => {
                p.setSettingsTab('Plugins')
                p.go('settings')
              }}
            />
          )
        }
      />
      <div className="two-pane resource-layout">
        <Panel title={config.label}>
          <div className="list-toolbar">
            <Filter
              value={q}
              onChange={setQ}
              placeholder={'Search ' + config.title.toLowerCase()}
            />
            <small>{rows.length} items</small>
          </div>
          {rows.map((r) => (
            <button
              className={
                'message-row ' + (r.name === selected ? 'selected' : '')
              }
              key={r.name}
              onClick={() => {
                setSelected(r.name)
                setTab('Overview')
              }}
            >
              <div className="row-icon">
                <Icon size={18} />
              </div>
              <div>
                <strong>{r.name}</strong>
                <small>{r.description}</small>
              </div>
              <Status value={status[r.name] || r.state} />
            </button>
          ))}
          {!rows.length && <Empty />}
        </Panel>
        <Panel>
          {current ? (
            <>
              <div className="list-toolbar">
                <Tabs
                  items={['Overview', 'Activity']}
                  value={tab}
                  onChange={setTab}
                />
              </div>
              <div className="reader">
                <div className="resource-avatar">
                  <Icon size={28} />
                </div>
                <h2>{current.name}</h2>
                <p className="muted">{current.description}</p>
                <Status value={status[current.name] || current.state} />
                {tab === 'Overview' ? (
                  <>
                    <p>{current.detail}</p>
                    <dl>
                      <dt>Scope</dt>
                      <dd>Local preview</dd>
                      <dt>Last checked</dt>
                      <dd>Today · synthetic</dd>
                    </dl>
                    {p.page === 'home' ? (
                      <Button
                        label={
                          status[current.name] === 'Stopped'
                            ? 'Start preview service'
                            : 'Stop preview service'
                        }
                        variant="secondary"
                        onClick={() => {
                          setStatus((x) => ({
                            ...x,
                            [current.name]:
                              x[current.name] === 'Stopped'
                                ? 'Running'
                                : 'Stopped',
                          }))
                          p.notify('Simulated process state changed')
                        }}
                      />
                    ) : p.page === 'workers' ? (
                      <Button
                        label="View work assignments"
                        onClick={() => p.go('team')}
                      />
                    ) : p.page === 'community' ? (
                      <Button
                        label="Review installed plugins"
                        onClick={() => {
                          p.setSettingsTab('Plugins')
                          p.go('settings')
                        }}
                      />
                    ) : p.page === 'connectors' ? (
                      <Button
                        label="Run preview diagnostic"
                        onClick={() =>
                          p.notify(
                            'Synthetic diagnostic passed; nothing contacted',
                          )
                        }
                      />
                    ) : (
                      <Button
                        label="Inspect example"
                        onClick={() =>
                          p.notify(
                            'Example details are shown; no live data accessed',
                          )
                        }
                      />
                    )}
                  </>
                ) : (
                  <>
                    <Row
                      title="Example activity recorded"
                      sub="Today · 10:12"
                      icon={<Activity size={17} />}
                    />
                    <Row
                      title="Configuration reviewed"
                      sub="Yesterday"
                      icon={<FileText size={17} />}
                    />
                  </>
                )}
              </div>
            </>
          ) : (
            <Empty text="Choose an item." />
          )}
        </Panel>
      </div>
      {modal && (
        <div className="modal-backdrop" onClick={() => setModal(false)}>
          <form
            className="dialog"
            onClick={(e) => e.stopPropagation()}
            onSubmit={(e) => {
              e.preventDefault()
              if (name.trim()) {
                setCreated((x) => [
                  ...x,
                  {
                    name: name.trim(),
                    description: 'Synthetic entry',
                    state: 'Ready',
                    detail: 'Created for design review only.',
                  },
                ])
                setSelected(name.trim())
                setName('')
                setModal(false)
                p.notify('Preview entry created')
              }
            }}
          >
            <h2>{config.action}</h2>
            <label>
              Name
              <input
                autoFocus
                value={name}
                onChange={(e) => setName(e.target.value)}
                placeholder="Example name"
              />
            </label>
            <p>No account, tool or machine settings will be changed.</p>
            <div className="actions">
              <Button label="Cancel" onClick={() => setModal(false)} />
              <Button
                label="Create example"
                variant="primary"
                type="submit"
                isDisabled={!name.trim()}
              />
            </div>
          </form>
        </div>
      )}
    </div>
  )
}
function Analytics(p: Props) {
  const [period, setPeriod] = useState('7 days')
  const nums =
    period === '7 days' ? [4, 8, 6, 12, 7, 10, 5] : [8, 12, 9, 15, 11, 13, 10]
  return (
    <div className="page overview">
      <Heading
        title="Analytics"
        sub="Historical usage, not another live task dashboard."
        actions={
          <Tabs
            items={['7 days', '30 days']}
            value={period}
            onChange={setPeriod}
          />
        }
      />
      <div className="work-metrics">
        {[
          ['Runs', period === '7 days' ? '52' : '128'],
          ['Completed', '43'],
          ['Reviews', '8'],
          ['Avg. duration', '4m 16s'],
        ].map(([title, n]) => (
          <div className="metric" key={title}>
            <span>{title}</span>
            <strong>{n}</strong>
          </div>
        ))}
      </div>
      <Panel title="Agent activity" description="Illustrative run volume">
        <div
          className="chart"
          aria-label={'Synthetic agent run chart for ' + period}
        >
          {nums.map((v, i) => (
            <div className="bar-column" key={i}>
              <span>{v}</span>
              <div className="bar" style={{ height: v * 13 }} />
              <small>
                {['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'][i]}
              </small>
            </div>
          ))}
        </div>
      </Panel>
      <Panel title="By agent">
        {agents.map((a, i) => (
          <Row
            key={a[0]}
            title={a[0]}
            sub={a[1]}
            icon={<Bot size={17} />}
            end={<span>{nums[i]} runs</span>}
          />
        ))}
      </Panel>
    </div>
  )
}
export function ToolView(p: Props) {
  return p.page === 'analytics' ? <Analytics {...p} /> : <ResourceView {...p} />
}
