import { create } from 'zustand'
import type { NoteCategory } from '../stores/writer-assistant-store'

type Draft = { category: NoteCategory; title: string; content: string }
const blank: Draft = { category: 'idea', title: '', content: '' }
const useDraftCache = create<Record<string, Draft>>(() => ({}))
const keyFor = (id: string) => 'leekwriter.note-draft.v1.' + id

export function readNoteDraft(id: string): Draft {
  if (useDraftCache.getState()[keyFor(id)]) return useDraftCache.getState()[keyFor(id)]
  try {
    const value = JSON.parse(localStorage.getItem(keyFor(id)) ?? 'null')
    if (typeof value?.title === 'string' && typeof value.content === 'string'
      && ['idea', 'foreshadow', 'quote', 'todo'].includes(value.category)) return value
  } catch { /* Local storage can be unavailable. */ }
  return blank
}

export function updateNoteDraft(id: string, patch: Partial<Draft>) {
  const key = keyFor(id)
  const next = { ...readNoteDraft(id), ...patch }
  useDraftCache.setState({ [key]: next })
  try {
    if (next.title || next.content) localStorage.setItem(key, JSON.stringify(next))
    else localStorage.removeItem(key)
    return true
  } catch { return false }
}

export function useNoteDraft(id: string) {
  const current = useDraftCache(s => s[keyFor(id)])
  return current ?? readNoteDraft(id)
}
