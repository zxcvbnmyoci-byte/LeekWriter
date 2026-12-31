import { create } from 'zustand'
import { ipc } from './ipc-client'
import { useWriterAssistantStore, type WriterNote } from '../stores/writer-assistant-store'
import type { ProjectSessionContext } from '../shared/ipc-channels'
import { isProjectSessionCurrent } from '../components/project-session-gate'

export type Note = Omit<WriterNote, 'projectKey'>
type Notebook = { lease?: string; revision: string; notes: Note[]; failed?: boolean; saving?: boolean }
const empty: Notebook = { revision: '', notes: [] }
export const useNotebook = create<Notebook>(() => empty)

function decode(raw: string): Note[] {
  const notes: Note[] = JSON.parse(raw)
  if (!Array.isArray(notes) || notes.some(n => !n || typeof n.id !== 'string' || typeof n.title !== 'string'
    || typeof n.content !== 'string' || typeof n.pinned !== 'boolean' || !Number.isFinite(n.updatedAt)
    || !['idea', 'quote', 'foreshadow', 'todo'].includes(n.category))) throw new Error('INVALID_NOTES')
  return notes
}

export async function loadNotes(session: ProjectSessionContext | null) {
  useNotebook.setState(empty, true)
  if (!session) return
  try {
    let raw = await ipc.invokeWithProjectSession(session, 'db:notes-get', session.projectPath)
    if (!isProjectSessionCurrent(session)) return
    if (raw === '') {
      const legacy = useWriterAssistantStore.getState().notes.filter(note => note.projectKey === session.projectPath)
        .map(({ id, title, content, category, updatedAt, pinned }) => ({ id, title, content, category, updatedAt, pinned }))
      if (legacy.length) {
        const migrated = JSON.stringify(legacy)
        decode(migrated)
        const result = await ipc.invokeWithProjectSession(session, 'db:notes-save', '', migrated, session.projectPath)
        if (result.success) useWriterAssistantStore.getState().clearProjectNotes(session.projectPath)
        raw = result.success ? migrated : await ipc.invokeWithProjectSession(session, 'db:notes-get', session.projectPath)
        if (!raw) throw new Error('NOTES_MIGRATION_FAILED')
      }
    }
    if (isProjectSessionCurrent(session)) useNotebook.setState({ notes: decode(raw || '[]'), revision: raw, lease: session.leaseId })
  } catch {
    if (isProjectSessionCurrent(session)) useNotebook.setState({ failed: true })
  }
}

export async function saveNotes(session: ProjectSessionContext | null, notes: Note[]) {
  const state = useNotebook.getState()
  if (!session || state.lease !== session.leaseId || state.saving || !isProjectSessionCurrent(session)) return false
  const revision = JSON.stringify(notes)
  useNotebook.setState({ saving: true })
  try {
    const result = await ipc.invokeWithProjectSession(session, 'db:notes-save', state.revision, revision, session.projectPath)
    if (!result.success || !isProjectSessionCurrent(session)) return false
    useNotebook.setState({ notes, revision })
    return true
  } catch { return false }
  finally { if (isProjectSessionCurrent(session)) useNotebook.setState({ saving: false }) }
}
