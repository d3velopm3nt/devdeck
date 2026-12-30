import { useLayoutEffect } from 'react'
import { useApp } from '../../store'

/** Normalize saved identifiers without eagerly loading the Work implementation. */
export function LegacyWorkRedirect({ view }: { view: 'sessions' | 'activity' }) {
  const navigate = useApp(s => s.setRailView)
  useLayoutEffect(() => navigate(view), [navigate, view])
  return null
}
