import { useState } from 'react'
import {
  ArrowRight,
  ArrowUpRight,
  Bot,
  Calendar,
  Check,
  ChevronRight,
  Clock,
  Code,
  FileText,
  Folder,
  GitBranch,
  Inbox,
  Layers,
  Mail,
  MessageSquare,
  Plus,
  Search,
  Send,
  Terminal,
  X,
} from 'lucide-react'
import { Switch } from '@astryxdesign/core/Switch'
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
  InlineLink,
  DecisionIcon,
} from './ui'
import {
  pages,
  events,
  messages,
  integrations,
  agents,
  repositories,
  services,
  type PageId,
  type Task,
} from './model'
import { ToolView } from './tools'
export type Props = {
  page: PageId
  tasks: Task[]
  go: (p: PageId) => void
  updateTask: (id: string, state: Task['state']) => void
  addTask: (title: string) => void
  enabled: Record<string, boolean>
  toggle: (id: string, value: boolean) => void
  menuVisible: Record<string, boolean>
  changeMenu: (id: string, value: boolean) => void
  workspace: string
  setWorkspace: (v: string) => void
  notify: (message: string) => void
  mode: 'light' | 'dark'
  setMode: (m: 'light' | 'dark') => void
  selectedTask: string | null
  setSelectedTask: (id: string | null) => void
  settingsTab: string
  setSettingsTab: (s: string) => void
}
function Today(p: Props) {
  const review = p.tasks.filter((t) => t.state === 'Review')
  return (
    <div className="page overview">
      <Heading
        title="Today"
        sub="A clear view of what needs your attention."
        actions={
          <span className="date-label">
            <Calendar size={16} /> Thursday, 31 December
          </span>
        }
      />
      <div className="overview-grid">
        <div className="main-column">
          <Panel
            title="Needs your attention"
            description="Decisions waiting for you"
            action={
              <Badge
                variant={review.length ? 'warning' : 'neutral'}
                label={review.length + ' pending'}
              />
            }
          >
            {review.length ? (
              review.map((t) => (
                <Row
                  key={t.id}
                  title={t.title}
                  sub={t.project + ' · ' + t.id + ' · ' + t.owner}
                  icon={<DecisionIcon state={t.state} />}
                  end={<Status value="Review" />}
                  onClick={() => {
                    p.setSelectedTask(t.id)
                    p.go('inbox')
                  }}
                />
              ))
            ) : (
              <Empty text="You're all caught up." />
            )}
            <div className="panel-footer">
              <InlineLink label="Open Inbox" onClick={() => p.go('inbox')} />
            </div>
          </Panel>
          <Panel title="Pick up where you left off">
            {p.tasks
              .filter((t) => t.state === 'Running' || t.state === 'Queued')
              .slice(0, 3)
              .map((t) => (
                <Row
                  key={t.id}
                  title={t.title}
                  sub={t.project + ' · ' + t.owner}
                  icon={<Layers size={18} />}
                  end={<Status value={t.state} />}
                  onClick={() => {
                    p.setSelectedTask(t.id)
                    p.go('team')
                  }}
                />
              ))}
          </Panel>
          <Panel title="Recent activity">
            <Row
              title="Plugin host checks finished"
              sub="DevDeck · 09:42"
              icon={<Check size={17} />}
              end={<small>Verifier</small>}
            />
            <Row
              title="Navigation refinement started"
              sub="DevDeck · 10:14"
              icon={<GitBranch size={17} />}
              end={<small>Builder</small>}
            />
          </Panel>
        </div>
        <div className="side-column">
          <Panel
            title="This week"
            action={
              <Button
                label="Calendar"
                variant="ghost"
                size="sm"
                onClick={() => p.go('calendar')}
              />
            }
          >
            {events.slice(0, 3).map((e) => (
              <Row
                key={e.name}
                title={e.name}
                sub={e.project}
                icon={<Clock size={17} />}
                end={<span className="mono">{e.time}</span>}
              />
            ))}
          </Panel>
          <Panel title="Your workspace">
            <Row
              title="DevDeck"
              sub="2 active items"
              icon={<Folder size={17} />}
              onClick={() => {
                p.setWorkspace('DevDeck')
                p.go('projects')
              }}
            />
            <Row
              title="PageUsher"
              sub="1 queued item"
              icon={<Folder size={17} />}
              onClick={() => {
                p.setWorkspace('PageUsher')
                p.go('projects')
              }}
            />
            <Row
              title="TrackX"
              sub="1 queued item"
              icon={<Folder size={17} />}
              onClick={() => {
                p.setWorkspace('TrackX')
                p.go('projects')
              }}
            />
          </Panel>
        </div>
      </div>
    </div>
  )
}
function Work(p: Props) {
  const [filter, setFilter] = useState(''),
    [state, setState] = useState('All'),
    [project, setProject] = useState('All projects'),
    [newTask, setNewTask] = useState(false),
    [name, setName] = useState('')
  const records = p.tasks.filter(
    (t) =>
      (state === 'All' || t.state === state) &&
      (project === 'All projects' || t.project === project) &&
      (t.title + ' ' + t.id + ' ' + t.owner)
        .toLowerCase()
        .includes(filter.toLowerCase()),
  )
  const current = p.tasks.find((t) => t.id === p.selectedTask)
  return (
    <div className="page">
      <Heading
        title="Work"
        sub="One place for goals, tasks, runs and reviews."
        actions={
          <Button
            label="New task"
            icon={<Plus size={16} />}
            variant="primary"
            onClick={() => setNewTask(true)}
          />
        }
      />
      <div className={'split-work ' + (current ? 'with-detail' : '')}>
        <Panel>
          <div className="list-toolbar">
            <Tabs
              items={['All', 'Queued', 'Running', 'Review', 'Done']}
              value={state}
              onChange={setState}
            />
            <select
              aria-label="Project filter"
              value={project}
              onChange={(e) => setProject(e.target.value)}
            >
              <option>All projects</option>
              {['DevDeck', 'PageUsher', 'TrackX'].map((x) => (
                <option key={x}>{x}</option>
              ))}
            </select>
            <Filter
              value={filter}
              onChange={setFilter}
              placeholder="Search tasks"
            />
          </div>
          <div className="table-wrap">
            <table>
              <thead>
                <tr>
                  <th>Task</th>
                  <th>Project</th>
                  <th>Owner</th>
                  <th>Status</th>
                </tr>
              </thead>
              <tbody>
                {records.map((t) => (
                  <tr
                    key={t.id}
                    className={current?.id === t.id ? 'selected' : ''}
                    onClick={() => p.setSelectedTask(t.id)}
                  >
                    <td>
                      <button
                        className="cell-link"
                        onClick={() => p.setSelectedTask(t.id)}
                      >
                        <small>{t.id}</small>
                        <strong>{t.title}</strong>
                      </button>
                    </td>
                    <td>{t.project}</td>
                    <td>{t.owner}</td>
                    <td>
                      <Status value={t.state} />
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          {!records.length && <Empty />}
          <div className="table-footer">{records.length} tasks</div>
        </Panel>
        {current && (
          <Panel>
            <div className="detail-top">
              <span className="muted">
                {current.id} · {current.project}
              </span>
              <button
                className="icon-button"
                aria-label="Close task details"
                onClick={() => p.setSelectedTask(null)}
              >
                <X size={18} />
              </button>
            </div>
            <div className="detail-body">
              <Status value={current.state} />
              <h2>{current.title}</h2>
              <p>{current.detail}</p>
              <dl>
                <dt>Assigned to</dt>
                <dd>{current.owner}</dd>
                <dt>Last updated</dt>
                <dd>{current.time}</dd>
              </dl>
              {current.state === 'Review' ? (
                <Button
                  label="Review in Inbox"
                  variant="primary"
                  onClick={() => p.go('inbox')}
                />
              ) : current.state === 'Queued' ? (
                <Button
                  label="Start preview task"
                  variant="primary"
                  onClick={() => p.updateTask(current.id, 'Running')}
                />
              ) : current.state === 'Running' ? (
                <Button
                  label="Request review"
                  variant="primary"
                  onClick={() => p.updateTask(current.id, 'Review')}
                />
              ) : (
                <Badge label="Complete" variant="success" />
              )}
            </div>
          </Panel>
        )}
      </div>
      {newTask && (
        <div className="modal-backdrop" onClick={() => setNewTask(false)}>
          <form
            className="dialog"
            onClick={(e) => e.stopPropagation()}
            onSubmit={(e) => {
              e.preventDefault()
              if (name.trim()) {
                p.addTask(name.trim())
                setNewTask(false)
                setName('')
              }
            }}
          >
            <h2>New task</h2>
            <p>Creates a synthetic work item only.</p>
            <label>
              Task name
              <input
                autoFocus
                value={name}
                placeholder="What needs doing?"
                onChange={(e) => setName(e.target.value)}
              />
            </label>
            <div className="actions">
              <Button label="Cancel" onClick={() => setNewTask(false)} />
              <Button
                label="Create task"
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
function Decisions(p: Props) {
  const [tab, setTab] = useState('Needs review')
  const rows = p.tasks.filter((t) =>
    tab === 'Needs review' ? t.state === 'Review' : t.state === 'Done',
  )
  const current = rows.find((t) => t.id === p.selectedTask) || rows[0]
  return (
    <div className="page">
      <Heading
        title="Inbox"
        sub="Review decisions and requests without searching across projects."
      />
      <div className="two-pane">
        <Panel>
          <div className="list-toolbar">
            <Tabs
              items={['Needs review', 'Resolved']}
              value={tab}
              onChange={setTab}
            />
          </div>
          {rows.map((t) => (
            <button
              className={
                'message-row ' + (current?.id === t.id ? 'selected' : '')
              }
              key={t.id}
              onClick={() => p.setSelectedTask(t.id)}
            >
              <div>
                <strong>{t.title}</strong>
                <small>
                  {t.project} · {t.owner}
                </small>
              </div>
              <Status value={t.state} />
            </button>
          ))}
          {!rows.length && <Empty text="No decisions in this view." />}
        </Panel>
        <Panel>
          {current ? (
            <div className="reader">
              <Badge
                label={
                  current.state === 'Review' ? 'Decision required' : 'Resolved'
                }
                variant={current.state === 'Review' ? 'warning' : 'success'}
              />
              <h2>{current.title}</h2>
              <p className="muted">
                {current.id} · {current.project} · {current.owner}
              </p>
              <p>{current.detail}</p>
              <div className="info-callout">
                Review the evidence before deciding. This preview does not
                approve a real run or merge code.
              </div>
              <div className="actions">
                {current.state === 'Review' && (
                  <>
                    <Button
                      label="Request changes"
                      onClick={() => p.updateTask(current.id, 'Queued')}
                    />
                    <Button
                      label="Approve preview"
                      variant="primary"
                      onClick={() => p.updateTask(current.id, 'Done')}
                    />
                  </>
                )}
                <Button
                  label="View task"
                  variant="ghost"
                  onClick={() => {
                    p.setSelectedTask(current.id)
                    p.go('team')
                  }}
                />
              </div>
            </div>
          ) : (
            <Empty text="You're all caught up." />
          )}
        </Panel>
      </div>
    </div>
  )
}
function Chat(p: Props) {
  const [thread, setThread] = useState('DevDeck planning'),
    [text, setText] = useState(''),
    [sent, setSent] = useState<string[]>([])
  return (
    <div className="page">
      <Heading
        title="Chat"
        sub="Conversations with your assistant and teams."
        actions={
          <Button
            label="New conversation"
            icon={<Plus size={16} />}
            variant="primary"
            onClick={() => {
              setThread('New conversation')
              setSent([])
            }}
          />
        }
      />
      <div className="two-pane chat-layout">
        <Panel title="Conversations">
          {[
            'DevDeck planning',
            'Product questions',
            'Release review',
            'New conversation',
          ].map((t) => (
            <button
              className={'message-row ' + (t === thread ? 'selected' : '')}
              key={t}
              onClick={() => {
                setThread(t)
                setSent([])
              }}
            >
              <MessageSquare size={17} />
              <div>
                <strong>{t}</strong>
                <small>Assistant · Local preview</small>
              </div>
            </button>
          ))}
        </Panel>
        <Panel>
          <div className="chat-main">
            <div className="list-toolbar">
              <div className="agent-avatar">
                <Bot size={18} />
              </div>
              <div>
                <strong>{thread}</strong>
                <small className="block muted">DevDeck assistant</small>
              </div>
              <Badge label="Preview" variant="neutral" />
            </div>
            <div className="chat-scroll">
              <div className="chat-bubble bot">
                <small>Assistant</small>
                <p>
                  {thread === 'New conversation'
                    ? 'What would you like to work on?'
                    : 'How can we make the next step simpler? We can review the project, plan a change, or inspect its outstanding decisions.'}
                </p>
              </div>
              {sent.map((s, i) => (
                <div key={i} className="chat-bubble user">
                  <small>You</small>
                  <p>{s}</p>
                </div>
              ))}
              {sent.length > 0 && (
                <div className="chat-bubble bot">
                  <small>Preview</small>
                  <p>Message captured locally. No model has been called.</p>
                </div>
              )}
            </div>
            <form
              className="composer"
              onSubmit={(e) => {
                e.preventDefault()
                if (text.trim()) {
                  setSent((a) => [...a, text.trim()])
                  setText('')
                }
              }}
            >
              <textarea
                aria-label="Message"
                placeholder="Write a message…"
                value={text}
                onChange={(e) => setText(e.target.value)}
              />
              <Button
                label="Send"
                icon={<Send size={16} />}
                variant="primary"
                type="submit"
                isDisabled={!text.trim()}
              />
            </form>
          </div>
        </Panel>
      </div>
    </div>
  )
}
function Spaces(p: Props) {
  const space = p.workspace,
    setSpace = p.setWorkspace
  const [tab, setTab] = useState('README.md'),
    [term, setTerm] = useState(''),
    [lines, setLines] = useState<string[]>([])
  return (
    <div className="page">
      <Heading
        title="Spaces"
        sub="Your project files, documents and terminals."
        actions={
          <Button
            label="Open terminal"
            icon={<Terminal size={16} />}
            onClick={() => setTab('Terminal')}
          />
        }
      />
      <div className="spaces-layout">
        <Panel>
          <div className="list-toolbar">
            <select
              aria-label="Workspace project"
              value={space}
              onChange={(e) => {
                setSpace(e.target.value)
                setTab('README.md')
              }}
            >
              {['DevDeck', 'PageUsher', 'TrackX'].map((x) => (
                <option key={x}>{x}</option>
              ))}
            </select>
          </div>
          <div className="tree">
            <div className="tree-label">
              <Folder size={16} /> {space}
            </div>
            {['README.md', 'ROADMAP.md', 'src/App.tsx', 'Terminal'].map((t) => (
              <button
                key={t}
                onClick={() => setTab(t)}
                className={tab === t ? 'selected' : ''}
              >
                {t === 'Terminal' ? (
                  <Terminal size={15} />
                ) : (
                  <FileText size={15} />
                )}{' '}
                {t}
              </button>
            ))}
          </div>
        </Panel>
        <Panel>
          <div className="editor-tabs">
            <Tabs
              items={['README.md', 'ROADMAP.md', 'src/App.tsx', 'Terminal']}
              value={tab}
              onChange={setTab}
            />
          </div>
          {tab === 'Terminal' ? (
            <div className="terminal">
              <pre>
                PS C:\code\{space.toLowerCase()}&gt; # Preview only{'\n'}
                {lines.join('\n')}
              </pre>
              <form
                onSubmit={(e) => {
                  e.preventDefault()
                  if (term.trim()) {
                    setLines((x) => [
                      ...x,
                      '> ' + term,
                      '[Simulated] No command executed.',
                    ])
                    setTerm('')
                  }
                }}
              >
                <input
                  aria-label="Example command"
                  value={term}
                  onChange={(e) => setTerm(e.target.value)}
                  placeholder="Type example command"
                />
                <Button label="Simulate" size="sm" type="submit" />
              </form>
            </div>
          ) : (
            <article className="document">
              <p className="eyebrow">
                {space} / {tab}
              </p>
              {tab.endsWith('.tsx') ? (
                <pre>
                  {
                    'export function App() {\n  return <Workspace />\n}\n\n// Example source, read-only'
                  }
                </pre>
              ) : (
                <>
                  <h2>{tab === 'README.md' ? space : 'Roadmap'}</h2>
                  <p>
                    {tab === 'README.md'
                      ? 'A project overview with documentation, work and local services.'
                      : 'Next: review outstanding work, test the preview and prepare a release.'}
                  </p>
                  <h3>Getting started</h3>
                  <p>
                    Open a document from the explorer or inspect the repository
                    in GitHub.
                  </p>
                  <Button
                    label="View repository"
                    variant="ghost"
                    onClick={() => p.go('github')}
                  />
                </>
              )}
            </article>
          )}
        </Panel>
      </div>
    </div>
  )
}
function MailView(p: Props) {
  const [q, setQ] = useState(''),
    [selected, setSelected] = useState(0),
    [folder, setFolder] = useState('Inbox'),
    [read, setRead] = useState<number[]>([]),
    [compose, setCompose] = useState(false),
    [subject, setSubject] = useState(''),
    [body, setBody] = useState(''),
    [drafts, setDrafts] = useState<{ subject: string; body: string }[]>(() =>
      JSON.parse(sessionStorage.getItem('astryx-preview-drafts') || '[]'),
    )
  const visible = messages
    .map((m, i) => ({ ...m, i }))
    .filter((m) => folder !== 'Unread' || (m.unread && !read.includes(m.i)))
    .filter((m) =>
      (m.from + ' ' + m.subject + ' ' + m.preview)
        .toLowerCase()
        .includes(q.toLowerCase()),
    )
  const current = messages[selected]
  return (
    <div className="page">
      <Heading
        title="Mail"
        sub="Your connected mailboxes, separate from agent decisions."
        actions={
          <Button
            label="Compose"
            icon={<Plus size={16} />}
            variant="primary"
            onClick={() => setCompose(true)}
          />
        }
      />
      <div className="two-pane">
        <Panel>
          <div className="list-toolbar">
            <Tabs
              items={['Inbox', 'Unread', 'Drafts']}
              value={folder}
              onChange={setFolder}
            />
            <Filter value={q} onChange={setQ} placeholder="Search mail" />
          </div>
          {folder === 'Drafts' ? (
            drafts.length ? (
              drafts.map((d, i) => (
                <Row
                  key={i}
                  title={d.subject || 'Untitled draft'}
                  sub={d.body || 'Empty draft'}
                  onClick={() => {
                    setSubject(d.subject)
                    setBody(d.body)
                    setCompose(true)
                  }}
                />
              ))
            ) : (
              <Empty text="No saved example drafts." />
            )
          ) : (
            visible.map((m) => (
              <button
                className={
                  'message-row ' + (m.i === selected ? 'selected' : '')
                }
                key={m.i}
                onClick={() => {
                  setSelected(m.i)
                  setRead((x) => [...x, m.i])
                }}
              >
                <span
                  className={
                    'mail-dot ' +
                    (m.unread && !read.includes(m.i) ? 'unread' : '')
                  }
                />
                <div>
                  <strong>{m.from}</strong>
                  <span>{m.subject}</span>
                  <small>{m.preview}</small>
                </div>
                <small>{m.time}</small>
              </button>
            ))
          )}
        </Panel>
        <Panel>
          <article className="reader">
            <h2>{current.subject}</h2>
            <div className="sender">
              <div className="avatar">{current.from[0]}</div>
              <div>
                <strong>{current.from}</strong>
                <small className="block muted">
                  {current.time} · example message
                </small>
              </div>
            </div>
            <p>{current.body}</p>
            <Button
              label="Reply (preview)"
              onClick={() => {
                setSubject('Re: ' + current.subject)
                setCompose(true)
              }}
            />
          </article>
        </Panel>
      </div>
      {compose && (
        <div className="modal-backdrop" onClick={() => setCompose(false)}>
          <form
            className="dialog"
            onClick={(e) => e.stopPropagation()}
            onSubmit={(e) => {
              e.preventDefault()
              const next = [...drafts, { subject, body }]
              setDrafts(next)
              sessionStorage.setItem(
                'astryx-preview-drafts',
                JSON.stringify(next),
              )
              setCompose(false)
              setFolder('Drafts')
              p.notify('Preview draft saved — nothing sent')
            }}
          >
            <h2>Compose message</h2>
            <label>
              Subject
              <input
                value={subject}
                onChange={(e) => setSubject(e.target.value)}
              />
            </label>
            <label>
              Message
              <textarea
                rows={5}
                value={body}
                onChange={(e) => setBody(e.target.value)}
              />
            </label>
            <div className="actions">
              <Button label="Cancel" onClick={() => setCompose(false)} />
              <Button
                label="Save preview draft"
                variant="primary"
                type="submit"
              />
            </div>
          </form>
        </div>
      )}
    </div>
  )
}
function CalendarView(p: Props) {
  const [week, setWeek] = useState(0),
    [selected, setSelected] = useState(events[1])
  return (
    <div className="page">
      <Heading
        title="Calendar"
        sub="Time and commitments at a glance."
        actions={
          <>
            <Button
              label="Previous"
              size="sm"
              onClick={() => setWeek((x) => x - 1)}
            />
            <Button label="Today" size="sm" onClick={() => setWeek(0)} />
            <Button
              label="Next"
              size="sm"
              onClick={() => setWeek((x) => x + 1)}
            />
          </>
        }
      />
      <Panel
        title={
          week === 0
            ? '28 Dec – 1 Jan'
            : week < 0
              ? 'Previous week ' + Math.abs(week)
              : 'Following week ' + week
        }
      >
        <div className="calendar-grid">
          {['Mon', 'Tue', 'Wed', 'Thu', 'Fri'].map((day, i) => (
            <div className="calendar-day" key={day}>
              <div className="day-header">
                <strong>{day}</strong>
                <small>{week === 0 ? [28, 29, 30, 31, 1][i] : '—'}</small>
              </div>
              {[
                '09:00',
                '10:00',
                '11:00',
                '12:00',
                '13:00',
                '14:00',
                '15:00',
              ].map((time) => (
                <div className="calendar-slot" key={time}>
                  <small>{time}</small>
                  {week === 0 &&
                    events
                      .filter((e) => e.day === i && e.time === time)
                      .map((e) => (
                        <button
                          className={
                            'event ' +
                            (selected.name === e.name ? 'selected' : '')
                          }
                          key={e.name}
                          onClick={() => setSelected(e)}
                        >
                          <strong>{e.name}</strong>
                          <small>{e.project}</small>
                        </button>
                      ))}
                </div>
              ))}
            </div>
          ))}
        </div>
      </Panel>
      <Panel title="Selected event">
        <Row
          title={selected.name}
          sub={selected.project + ' · ' + selected.time}
          icon={<Calendar size={18} />}
          end={<Badge label="Example" variant="neutral" />}
        />
      </Panel>
    </div>
  )
}
function Settings(p: Props) {
  const [q, setQ] = useState(''),
    [detail, setDetail] = useState<string | null>(null)
  const count = Object.values(p.enabled).filter(Boolean).length
  return (
    <div className="page">
      <Heading
        title="Settings"
        sub="Personalize DevDeck and manage installed capabilities."
      />
      <div className="settings-layout">
        <Panel>
          {['General', 'Appearance', 'Plugins'].map((t) => (
            <button
              key={t}
              className={
                'setting-nav ' + (p.settingsTab === t ? 'selected' : '')
              }
              onClick={() => p.setSettingsTab(t)}
            >
              {t}
              <ChevronRight size={15} />
            </button>
          ))}
        </Panel>
        <div className="main-column">
          {p.settingsTab === 'Plugins' ? (
            <Panel
              title="Installed plugins"
              description={count + ' of 16 bundled features enabled'}
              action={
                <Button
                  label="Restore defaults"
                  onClick={() =>
                    pages
                      .filter((x) => x.route !== 'settings')
                      .forEach((x) => {
                        p.toggle(x.id, true)
                        p.changeMenu(x.id, true)
                      })
                  }
                />
              }
            >
              <div className="list-toolbar">
                <Filter value={q} onChange={setQ} placeholder="Find a plugin" />
                <small>Changes affect this preview only</small>
              </div>
              {pages
                .filter(
                  (x) =>
                    x.route !== 'settings' &&
                    (x.title + ' ' + x.id)
                      .toLowerCase()
                      .includes(q.toLowerCase()),
                )
                .map((x) => (
                  <div key={x.id}>
                    <div className="plugin-row">
                      <div className="row-icon">
                        <Layers size={18} />
                      </div>
                      <button
                        className="plugin-title row-copy"
                        aria-expanded={detail === x.id}
                        onClick={() => setDetail(detail === x.id ? null : x.id)}
                      >
                        <strong>{x.title}</strong>
                        <small>{x.description}</small>
                      </button>
                      <Status
                        value={p.enabled[x.id] ? 'Enabled' : 'Disabled'}
                      />
                      <Switch
                        label={'Enable ' + x.title}
                        isLabelHidden
                        value={p.enabled[x.id]}
                        onChange={(v) => p.toggle(x.id, v)}
                      />
                      <button
                        className="icon-button"
                        aria-label={'Details for ' + x.title}
                        onClick={() => setDetail(detail === x.id ? null : x.id)}
                      >
                        <ChevronRight size={16} />
                      </button>
                    </div>
                    {detail === x.id && (
                      <div className="plugin-detail">
                        <dl>
                          <dt>Package</dt>
                          <dd className="mono">{x.id}</dd>
                          <dt>Runtime</dt>
                          <dd>Bundled · trusted</dd>
                          <dt>Version</dt>
                          <dd>1.0.0</dd>
                          <dt>Navigation</dt>
                          <dd>
                            {x.group === 'primary'
                              ? 'Workspace'
                              : x.group === 'shared'
                                ? 'Communication / shared'
                                : 'Build & manage'}
                          </dd>
                        </dl>
                        <Switch
                          label={'Show ' + x.title + ' in navigation'}
                          value={p.menuVisible[x.id]}
                          onChange={(v) => p.changeMenu(x.id, v)}
                        />
                        <p className="muted">
                          Menu visibility never changes whether this plugin is
                          enabled. Lifecycle health, dependencies and
                          capabilities are checked by the real host, not this
                          preview.
                        </p>
                      </div>
                    )}
                  </div>
                ))}
            </Panel>
          ) : p.settingsTab === 'Appearance' ? (
            <Panel title="Appearance">
              <div className="setting-section">
                <h3>Color mode</h3>
                <p>One design language across all features.</p>
                <div className="choice-row">
                  {(['light', 'dark'] as const).map((m) => (
                    <button
                      key={m}
                      onClick={() => p.setMode(m)}
                      className={
                        'theme-choice ' + (m === p.mode ? 'chosen' : '')
                      }
                    >
                      <div className={'theme-picture ' + m}>
                        <i />
                        <i />
                        <i />
                      </div>
                      <strong>{m === 'light' ? 'Light' : 'Dark'}</strong>
                    </button>
                  ))}
                </div>
              </div>
            </Panel>
          ) : (
            <Panel title="General">
              <Row
                title="Workspace data"
                sub="Local-first · synthetic review mode"
                end={<Status value="Ready" />}
              />
              <Row
                title="Design system"
                sub="Astryx Neutral · 0.7.36"
                end={<Badge label="Pinned" />}
              />
              <Row
                title="Plugin management"
                sub="Enable, disable and inspect features"
                onClick={() => p.setSettingsTab('Plugins')}
              />
              <Row
                title="Appearance"
                sub="Light and dark visual themes"
                onClick={() => p.setSettingsTab('Appearance')}
              />
            </Panel>
          )}
        </div>
      </div>
    </div>
  )
}
export function View(p: Props) {
  switch (p.page) {
    case 'today':
      return <Today {...p} />
    case 'team':
      return <Work {...p} />
    case 'inbox':
      return <Decisions {...p} />
    case 'chat':
      return <Chat {...p} />
    case 'projects':
      return <Spaces {...p} />
    case 'mail':
      return <MailView {...p} />
    case 'calendar':
      return <CalendarView {...p} />
    case 'settings':
      return <Settings {...p} />
    default:
      return <ToolView {...p} />
  }
}
