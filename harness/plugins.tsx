import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import App from '../src/App'
import { plugins } from '../src/plugins/runtime'
import { useApp } from '../src/store'
import { SEED } from './seed'
import { BUILTIN_FEATURES } from '../src/plugins/catalogue'
import { dockApi, openSingleton } from '../src/lib/dock'
import '../src/index.css'

const fixture = { reads: [] as number[], failRead: false, badReport: false }
SEED.issue_monitor_get = () => ({ raw: '', enabled: false, briefings: false, dispatch_enabled: false, sources: [], dispatches: [], bindings: [], warnings: [] })
SEED.visibility_snapshot = () => ({ products: [], sessions: [], warnings: [], config_raw: '' })
const conversation = { id: 'plugin-fixture-chat', title: 'Dev', started_at: '', updated_at: '', participants: [], messages: [] }
SEED.aiw_conversations = () => [conversation]
SEED.aiw_conversation = () => conversation
SEED.aiw_new_conversation = () => conversation
SEED.thread_context = () => ({ parts: [], tools: [], system_tokens: 0, context_tokens: 0, tool_tokens: 0, history_turns: 0, history_tokens: 0, total_tokens: 0 })
SEED.stash_counts = () => ({ all: 0, pinned: 0, notes: 0, screenshots: 0, clips: 0, code: 0, links: 0, errors: 0, secrets: 0, types: [], projects: [], tags: [] })
SEED.machine_status = () => ({ winget: [], scoop: [], scoop_available: false, winget_available: false })
SEED.layout_save = args => { localStorage.setItem('plugin-fixture.layout', String(args?.data)) }
SEED.layouts_list = () => {
  const data = localStorage.getItem('plugin-fixture.layout')
  return data ? [{ id: 1, name: '__autosave_v2__', data }] : []
}
;(SEED as Record<string, (args?: Record<string, unknown>) => unknown>).focus_current = () => null
;(SEED as Record<string, (args?: Record<string, unknown>) => unknown>).calls_usage = args => {
  fixture.reads.push(Number(args?.days))
  if (fixture.failRead) throw Error('Fixture usage unavailable')
  const row = { key: 'test-model', label: 'Example model', provider: 'mock', calls: 4, unreported: 1, input: 1000, output: 500, cache_read: 200, cache_write: 0 }
  return { ...row, since: 0, by_space: fixture.badReport ? null : [{ ...row, label: 'Example space' }], by_speaker: [{ ...row, label: 'Example agent' }], by_model: [row], by_day: [] }
}
const calls: Record<string, number> = {}
for (const [name, handler] of Object.entries(SEED)) {
  SEED[name] = args => { calls[name] = (calls[name] ?? 0) + 1; return handler(args) }
}
useApp.setState({ bottomCollapsed: true })
Object.assign(window, { __plugins: plugins, __pluginFixture: fixture, __app: useApp, __featureCatalogue: BUILTIN_FEATURES, __featureCalls: calls, __dockApi: dockApi, __openDocument: openSingleton })
createRoot(document.getElementById('root')!).render(<StrictMode><App /></StrictMode>)
