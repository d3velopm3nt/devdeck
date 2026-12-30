import { useApp } from '../../store'
import { MailView } from '../../components/MailView'
import { ContactsView } from '../../components/ContactsView'

export function MailPage() {
  const pane = useApp(s => s.mailPane)
  return pane === 'contacts' ? <ContactsView /> : <MailView />
}
