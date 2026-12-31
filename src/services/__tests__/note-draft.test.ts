import { expect, it, vi } from 'vitest'

it('restores unsaved notes only for the same book and clears saved text across restarts', async () => {
  const data = new Map<string, string>()
  vi.stubGlobal('localStorage', {
    setItem: (key: string, value: string) => data.set(key, value),
    getItem: (key: string) => data.get(key),
    removeItem: (key: string) => data.delete(key),
  })
  try {
    const { updateNoteDraft } = await import('../note-draft')
    expect(updateNoteDraft('a', { content: '潮水', category: 'idea' })).toBe(true)
    vi.resetModules()
    const draft = await import('../note-draft')
    expect(draft.readNoteDraft('a').content).toBe('潮水')
    expect(draft.readNoteDraft('b').content).toBe('')
    draft.updateNoteDraft('a', { content: '', title: '' })
    expect(data.size).toBe(0)
  } finally { vi.unstubAllGlobals() }
})
