// What a sync is doing, and how it ended.
//
// It sits under the search box because that is where the refresh button is:
// pressing something and having the answer appear elsewhere is the same as
// having no answer.

import { useApp } from '../store'
import { useLive } from '../liveStore'
import { Icon } from '../lib/icons'
import type { MailSyncProgress } from '../lib/types'

const folderName = (folder: string) => (folder === 'INBOX' ? 'Inbox' : folder)

const describe = (p: MailSyncProgress): string => {
  if (p.stage === 'saving') return `Saving ${folderName(p.folder)}: ${p.done} of ${p.total}`
  if (p.stage === 'downloading') return `Downloading ${folderName(p.folder)}…`
  return 'Connecting…'
}

export function MailSyncStatus() {
  const syncing = useApp((s) => s.mailSyncing)
  const openMailAccountEditor = useApp((s) => s.openMailAccountEditor)
  const progress = useLive((s) => s.mailSync)
  const results = useLive((s) => s.mailSyncResults)
  const clear = useLive((s) => s.setMailSyncResults)

  if (syncing) {
    // The server sends a folder in one piece and does not say how far along it
    // is, so there is a percentage only for the part that can be counted.
    const percent =
      progress?.stage === 'saving' && progress.total > 0
        ? Math.round((progress.done / progress.total) * 100)
        : undefined
    return (
      <div className="border-b border-line px-3 py-2">
        <div className="flex items-baseline gap-2 text-[11.5px] text-ink">
          <span className="min-w-0 truncate">
            {progress ? `Syncing ${progress.address}` : 'Fetching mail…'}
          </span>
          {progress && progress.accounts > 1 && (
            <span className="ml-auto shrink-0 font-mono text-[10px] text-muted">
              {progress.position} of {progress.accounts}
            </span>
          )}
        </div>
        <div
          role="progressbar"
          aria-label="Mail sync"
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={percent}
          className="mt-1.5 h-1 overflow-hidden rounded-full bg-raise"
        >
          <div
            className={`h-full rounded-full bg-indigo-500 ${
              percent == null ? 'w-full animate-pulse' : 'transition-[width]'
            }`}
            style={percent == null ? undefined : { width: `${percent}%` }}
          />
        </div>
        {progress && (
          <div className="mt-1 truncate text-[10.5px] text-muted">{describe(progress)}</div>
        )}
      </div>
    )
  }

  if (!results?.length) return null
  const failed = results.filter((r) => r.error)
  const count = results.reduce((n, r) => n + r.count, 0)
  return (
    <div role="status" className="flex items-start gap-2 border-b border-line px-3 py-2 text-[11.5px]">
      <Icon
        name={failed.length ? 'alert' : 'ok'}
        size={13}
        className={`mt-0.5 shrink-0 ${failed.length ? 'text-err' : 'text-ok'}`}
      />
      <div className="min-w-0 flex-1">
        <div className="text-ink">
          {failed.length
            ? `${failed.length} of ${results.length} account${results.length === 1 ? '' : 's'} could not sync`
            : 'Sync finished'}
        </div>
        <div className="text-[10.5px] text-muted">
          {count === 0 ? 'No new messages' : `${count} new message${count === 1 ? '' : 's'}`}
        </div>
        {failed.map((r) => (
          <div key={r.account_id} className="mt-1 text-[10.5px] leading-4 text-err">
            {r.address}: {r.error}{' '}
            <button
              className="text-accent hover:text-ink"
              onClick={() => openMailAccountEditor(r.account_id)}
            >
              Open settings
            </button>
          </div>
        ))}
      </div>
      <button
        className="shrink-0 rounded p-1 text-dim hover:bg-hover hover:text-ink"
        aria-label="Dismiss sync result"
        title="Dismiss"
        onClick={() => clear(null)}
      >
        <Icon name="close" size={11} />
      </button>
    </div>
  )
}
