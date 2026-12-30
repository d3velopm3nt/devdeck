import { type ReactNode } from 'react'
import { Button } from '@astryxdesign/core/Button'
import { Badge } from '@astryxdesign/core/Badge'
import {
  Search,
  ChevronRight,
  ArrowRight,
  Check,
  Circle,
  Clock,
  AlertCircle,
} from 'lucide-react'
export { Button, Badge }
export function Status({ value }: { value: string }) {
  const color = [
    'Running',
    'Connected',
    'Ready',
    'Done',
    'Enabled',
    'Installed',
    'Healthy',
    'Merged',
  ].includes(value)
    ? 'good'
    : ['Review', 'Needs review', 'Queued', 'Pending'].includes(value)
      ? 'warn'
      : ['Disabled', 'Stopped', 'Disconnected'].includes(value)
        ? 'quiet'
        : 'info'
  return (
    <span className={'status ' + color}>
      <i />
      {value}
    </span>
  )
}
export function Heading({
  title,
  sub,
  actions,
}: {
  title: string
  sub?: string
  actions?: ReactNode
}) {
  return (
    <header className="page-heading">
      <div>
        <h1>{title}</h1>
        {sub && <p>{sub}</p>}
      </div>
      <div className="actions">{actions}</div>
    </header>
  )
}
export function Panel({
  title,
  action,
  children,
  description,
}: {
  title?: string
  action?: ReactNode
  children: ReactNode
  description?: string
}) {
  return (
    <section className="panel">
      {title && (
        <div className="panel-heading">
          <div>
            <h2>{title}</h2>
            {description && <p>{description}</p>}
          </div>
          {action}
        </div>
      )}
      {children}
    </section>
  )
}
export function Filter({
  value,
  onChange,
  placeholder = 'Filter…',
}: {
  value: string
  onChange: (s: string) => void
  placeholder?: string
}) {
  return (
    <label className="filter">
      <Search size={16} />
      <input
        aria-label={placeholder}
        placeholder={placeholder}
        value={value}
        onChange={(e) => onChange(e.target.value)}
      />
    </label>
  )
}
export function Tabs({
  items,
  value,
  onChange,
}: {
  items: string[]
  value: string
  onChange: (v: string) => void
}) {
  return (
    <div className="tabs" role="tablist">
      {items.map((t) => (
        <button
          key={t}
          role="tab"
          aria-selected={t === value}
          onClick={() => onChange(t)}
        >
          {t}
        </button>
      ))}
    </div>
  )
}
export function Empty({
  text = 'Nothing matches this filter.',
}: {
  text?: string
}) {
  return (
    <div className="empty">
      <Circle size={24} />
      <p>{text}</p>
    </div>
  )
}
export function Row({
  title,
  sub,
  icon,
  end,
  onClick,
}: {
  title: string
  sub?: string
  icon?: ReactNode
  end?: ReactNode
  onClick?: () => void
}) {
  const content = (
    <>
      {icon && <div className="row-icon">{icon}</div>}
      <div className="row-copy">
        <strong>{title}</strong>
        {sub && <small>{sub}</small>}
      </div>
      {end && <div className="row-end">{end}</div>}
      {onClick && <ChevronRight className="row-chevron" size={15} />}
    </>
  )
  return onClick ? (
    <button className="row clickable" onClick={onClick}>
      {content}
    </button>
  ) : (
    <div className="row">{content}</div>
  )
}
export function InlineLink({
  label,
  onClick,
}: {
  label: string
  onClick: () => void
}) {
  return (
    <Button
      label={label}
      variant="ghost"
      size="sm"
      endContent={<ArrowRight size={14} />}
      onClick={onClick}
    />
  )
}
export function DecisionIcon({ state }: { state: string }) {
  return state === 'Done' ? (
    <Check size={17} />
  ) : state === 'Review' ? (
    <AlertCircle size={17} />
  ) : (
    <Clock size={17} />
  )
}
