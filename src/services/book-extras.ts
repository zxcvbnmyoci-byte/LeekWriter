import type { BookExtras, ProjectData } from '../shared/ipc-channels'
import { projectSessionContextFromProject, sameProjectSessionContext } from '../shared/project-session-context'
import { useProjectStore } from '../stores/project-store'
import { ipc } from './ipc-client'

// Serialize edits within a lease. A delayed acknowledgement cannot replace newer input.
const writes = new Map<string, Promise<boolean>>()
export function saveBookExtra<K extends keyof BookExtras>(book: ProjectData | null, key: K, value: Required<BookExtras>[K]) {
  const session = projectSessionContextFromProject(book)
  const current = useProjectStore.getState().currentProject
  if (!session || !current || !sameProjectSessionContext(session, projectSessionContextFromProject(current))) return Promise.resolve(false)
  useProjectStore.setState({ currentProject: { ...current, bookExtras: { ...current.bookExtras, [key]: value } } })
  const id = session.leaseId + key
  const save = () => ipc.invokeWithProjectSession(session, 'db:book-extra-save', key, value, session.projectPath)
    .then(result => result.success).catch(() => false)
  const pending = writes.get(id)?.then(save) ?? save()
  writes.set(id, pending)
  void pending.then(() => { if (writes.get(id) === pending) writes.delete(id) })
  return pending
}
