import { useEffect } from 'react'
import { useApp } from '../../store'
import * as ipc from '../../lib/ipc'
import { MailCompose } from '../../components/MailCompose'
import { MailAccountEditor } from '../../components/MailAccountEditor'
import { ConnectionEditor } from '../../components/ConnectionEditor'

export function MailShell() {
  useEffect(() => {
    const state = useApp.getState()
    void state.refreshMailAccounts(); void state.refreshMail(); void state.refreshMailContacts()
    let active = true
    const subscription = ipc.onMailSync(progress => { if (active) useApp.getState().ingestMailSync(progress) })
    return () => { active = false; void subscription.then(off => off()) }
  }, [])
  return <><MailCompose /><MailAccountEditor /></>
}

export function DatabaseShell() {
  useEffect(() => {
    void useApp.getState().refreshConnections()
    void useApp.getState().refreshConnQueries()
  }, [])
  return <ConnectionEditor />
}

export function GitHubShell() {
  const enabled = useApp(s => s.gitMonitorEnabled)
  const interval = useApp(s => s.gitMonitorIntervalMin)
  const workspace = useApp(s => s.activeWorkspaceId)
  useEffect(() => {
    if (!enabled) return
    const tick = () => { void useApp.getState().fetchGitStatus() }
    tick()
    const timer = setInterval(tick, Math.max(1, interval) * 60_000)
    return () => clearInterval(timer)
  }, [enabled, interval, workspace])
  return null
}

export function StashShell() {
  const project = useApp(s => s.selectedProject())
  const workspace = useApp(s => s.activeWorkspace())
  useEffect(() => {
    void ipc.stashSetContext(project?.id ?? null, project?.name ?? '', workspace?.name ?? '')
  }, [project?.id, project?.name, workspace?.name])
  useEffect(() => {
    let active = true
    const update = () => { if (active) useApp.getState().ingestStashItem() }
    const subscriptions = [ipc.onStashItem(update), ipc.onStashChanged(update), ipc.onStashShot(update)]
    return () => { active = false; for (const subscription of subscriptions) void subscription.then(off => off()) }
  }, [])
  return null
}
