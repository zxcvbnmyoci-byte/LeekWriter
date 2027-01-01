import { create } from 'zustand'
import { useThemeStore } from './theme-store'

export type WritingTheme = 'light' | 'green' | 'parchment' | 'dark'
export type PageWidthMode = 'narrow' | 'standard' | 'wide'
export type WriterDrawerTab = 'notes' | 'format' | 'assist' | 'checker' | 'stats'
export type NoteCategory = 'idea' | 'foreshadow' | 'quote' | 'todo'

const VALID_DRAWER_TABS: readonly WriterDrawerTab[] = ['notes', 'format', 'assist', 'checker', 'stats']

export interface DailyWritingStat {
  words: number
  minutes: number
  updatedAt: number
}

export interface WriterNote {
  id: string
  projectKey: string
  category: NoteCategory
  title: string
  content: string
  pinned: boolean
  updatedAt: number
}

export interface CustomWordRule {
  id: string
  word: string
  replacement: string
  note?: string
}

interface PersistedWriterData {
  writingTheme: WritingTheme
  fontSize: number
  lineHeight: number
  pageWidth: PageWidthMode
  dailyGoal: number
  dailyStats: Record<string, DailyWritingStat>
  quickBarOpen: boolean
  drawerOpen: boolean
  drawerTab: WriterDrawerTab
  notes: WriterNote[]
  customWordRules: CustomWordRule[]
  favoriteNames: string[]
  volumeTitlesByProject: Record<string, Record<number, string>>
}

const STORAGE_KEY = 'leekwriter.writer-assistant.v1'
const IDLE_RESET_MS = 10 * 60_000

const DEFAULT_WORD_RULES: CustomWordRule[] = [
  { id: 'builtin-1', word: '即然', replacement: '既然', note: '常见错别字' },
  { id: 'builtin-2', word: '按耐不住', replacement: '按捺不住', note: '常见错别字' },
  { id: 'builtin-3', word: '迫不及待', replacement: '迫不及待', note: '高频词提醒' },
  { id: 'builtin-4', word: '不由自主', replacement: '', note: '网文高频口癖词' },
  { id: 'builtin-5', word: '冷哼一声', replacement: '', note: '网文高频口癖词' },
  { id: 'builtin-6', word: '倒吸一口凉气', replacement: '', note: '网文高频口癖词' },
  { id: 'builtin-7', word: '竟然', replacement: '', note: '高频副词提醒' },
  { id: 'builtin-8', word: '恍然大悟', replacement: '', note: '高频成语提醒' },
]

export function todayDateKey(now = new Date()): string {
  const y = now.getFullYear()
  const m = String(now.getMonth() + 1).padStart(2, '0')
  const d = String(now.getDate()).padStart(2, '0')
  return `${y}-${m}-${d}`
}

function loadPersisted(): Partial<PersistedWriterData> {
  try {
    // Read-only upgrade fallback for unmigrated notes, volume titles and preferences.
    const raw = localStorage.getItem(STORAGE_KEY)
      ?? localStorage.getItem('yauwriter.writer-assistant.v1')
      ?? localStorage.getItem('pagekin.writer-assistant.v1')
    if (!raw) return {}
    const parsed = JSON.parse(raw) as Partial<PersistedWriterData>
    return parsed && typeof parsed === 'object' ? parsed : {}
  } catch {
    return {}
  }
}

function savePersisted(data: PersistedWriterData): void {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(data))
  } catch {
    // ignore quota errors
  }
}

function extractPersisted(state: WriterAssistantState): PersistedWriterData {
  return {
    writingTheme: state.writingTheme,
    fontSize: state.fontSize,
    lineHeight: state.lineHeight,
    pageWidth: state.pageWidth,
    dailyGoal: state.dailyGoal,
    dailyStats: state.dailyStats,
    quickBarOpen: state.quickBarOpen,
    drawerOpen: state.drawerOpen,
    drawerTab: state.drawerTab,
    notes: state.notes,
    customWordRules: state.customWordRules,
    favoriteNames: state.favoriteNames,
    volumeTitlesByProject: state.volumeTitlesByProject,
  }
}

/** 编辑器动作回调注册（供右侧工具栏、快捷标点条、取名器直接插入到当前正文光标处） */
export interface ActiveEditorBridge {
  insertText: (text: string, cursorOffsetBack?: number) => boolean
  replaceAllContent: (content: string) => boolean
  getContent: () => string
}

let activeEditorBridge: ActiveEditorBridge | null = null

export function registerActiveEditorBridge(bridge: ActiveEditorBridge | null): void {
  activeEditorBridge = bridge
}

export function getActiveEditorBridge(): ActiveEditorBridge | null {
  return activeEditorBridge
}

interface WriterAssistantState extends PersistedWriterData {
  sessionWords: number
  sessionStartedAt: number
  lastTypeAt: number
  nameGenOpen: boolean
  globalSearchOpen: boolean

  setWritingTheme: (theme: WritingTheme) => void
  setFontSize: (size: number) => void
  setLineHeight: (lh: number) => void
  setPageWidth: (width: PageWidthMode) => void
  setDailyGoal: (goal: number) => void
  toggleQuickBar: () => void
  setDrawerOpen: (open: boolean) => void
  toggleDrawer: (tab?: WriterDrawerTab) => void
  setDrawerTab: (tab: WriterDrawerTab) => void
  setNameGenOpen: (open: boolean) => void
  setGlobalSearchOpen: (open: boolean) => void
  setVolumeTitle: (projectKey: string, volumeIndex: number, title: string) => void

  recordWordDelta: (delta: number) => void
  clearProjectNotes: (projectKey: string) => void

  addWordRule: (word: string, replacement: string, note?: string) => void
  removeWordRule: (id: string) => void

  toggleFavoriteName: (name: string) => void
}

const initial = loadPersisted()

export const useWriterAssistantStore = create<WriterAssistantState>()((set, get) => {
  const persist = () => savePersisted(extractPersisted(get()))

  return {
    writingTheme: initial.writingTheme ?? 'light',
    fontSize: initial.fontSize ?? 18,
    lineHeight: initial.lineHeight ?? 2.0,
    pageWidth: initial.pageWidth ?? 'standard',
    dailyGoal: initial.dailyGoal ?? 4000,
    dailyStats: initial.dailyStats ?? {},
    quickBarOpen: initial.quickBarOpen ?? true,
    drawerOpen: initial.drawerOpen ?? true,
    drawerTab: initial.drawerTab && VALID_DRAWER_TABS.includes(initial.drawerTab) ? initial.drawerTab : 'notes',
    notes: initial.notes ?? [],
    customWordRules: initial.customWordRules && initial.customWordRules.length > 0 ? initial.customWordRules : DEFAULT_WORD_RULES,
    favoriteNames: initial.favoriteNames ?? [],
    volumeTitlesByProject: initial.volumeTitlesByProject ?? {},

    sessionWords: 0,
    sessionStartedAt: Date.now(),
    lastTypeAt: Date.now(),
    nameGenOpen: false,
    globalSearchOpen: false,

    setWritingTheme: (writingTheme) => {
      set({ writingTheme })
      useThemeStore.getState().setTheme(writingTheme === 'dark' ? 'dark' : 'light')
      persist()
    },

    setFontSize: (size) => {
      set({ fontSize: Math.max(14, Math.min(26, Math.round(size))) })
      persist()
    },

    setLineHeight: (lh) => {
      set({ lineHeight: Math.max(1.5, Math.min(2.6, Number(lh.toFixed(2)))) })
      persist()
    },

    setPageWidth: (pageWidth) => {
      set({ pageWidth })
      persist()
    },

    setDailyGoal: (goal) => {
      set({ dailyGoal: Math.max(500, Math.min(50000, Math.round(goal))) })
      persist()
    },

    toggleQuickBar: () => {
      set(s => ({ quickBarOpen: !s.quickBarOpen }))
      persist()
    },

    setDrawerOpen: (drawerOpen) => {
      set({ drawerOpen })
      persist()
    },

    toggleDrawer: (tab) => {
      set(s => {
        if (tab && (!s.drawerOpen || s.drawerTab !== tab)) {
          return { drawerOpen: true, drawerTab: tab }
        }
        return { drawerOpen: !s.drawerOpen }
      })
      persist()
    },

    setDrawerTab: (drawerTab) => {
      set({ drawerTab, drawerOpen: true })
      persist()
    },

    setNameGenOpen: (nameGenOpen) => set({ nameGenOpen }),

    setGlobalSearchOpen: (globalSearchOpen) => set({ globalSearchOpen }),

    setVolumeTitle: (projectKey, volumeIndex, title) => {
      const key = projectKey || '__default__'
      const trimmed = title.trim()
      set(s => {
        const current = { ...(s.volumeTitlesByProject[key] ?? {}) }
        if (trimmed) {
          current[volumeIndex] = trimmed
        } else {
          delete current[volumeIndex]
        }
        return {
          volumeTitlesByProject: {
            ...s.volumeTitlesByProject,
            [key]: current,
          },
        }
      })
      persist()
    },

    recordWordDelta: (delta) => {
      if (delta === 0) return
      const now = Date.now()
      const key = todayDateKey()
      set(s => {
        const prev = s.dailyStats[key] ?? { words: 0, minutes: 0, updatedAt: now }
        const idleReset = s.sessionWords === 0 || (now - s.lastTypeAt > IDLE_RESET_MS)
        const elapsedMin = now - s.lastTypeAt < 180_000 ? (now - s.lastTypeAt) / 60_000 : 0
        const nextTodayWords = Math.max(0, prev.words + delta)
        const nextDailyStats = {
          ...s.dailyStats,
          [key]: {
            words: nextTodayWords,
            minutes: Number((prev.minutes + elapsedMin).toFixed(2)),
            updatedAt: now,
          },
        }
        const baseSessionWords = idleReset ? 0 : s.sessionWords
        const nextSessionWords = Math.max(0, baseSessionWords + delta)
        const nextSessionStartedAt = idleReset ? now : s.sessionStartedAt
        return {
          dailyStats: nextDailyStats,
          sessionWords: nextSessionWords,
          sessionStartedAt: nextSessionStartedAt,
          lastTypeAt: now,
        }
      })
      persist()
    },

    clearProjectNotes: (projectKey) => {
      set(s => ({ notes: s.notes.filter(n => n.projectKey !== projectKey) }))
      persist()
    },

    addWordRule: (word, replacement, note) => {
      const clean = word.trim()
      if (!clean) return
      set(s => {
        if (s.customWordRules.some(r => r.word === clean)) return s
        return {
          customWordRules: [
            { id: `rule-${Date.now()}`, word: clean, replacement: replacement.trim(), note: note?.trim() || '自定义词条' },
            ...s.customWordRules,
          ],
        }
      })
      persist()
    },

    removeWordRule: (id) => {
      set(s => ({ customWordRules: s.customWordRules.filter(r => r.id !== id) }))
      persist()
    },

    toggleFavoriteName: (name) => {
      set(s => {
        const exists = s.favoriteNames.includes(name)
        return {
          favoriteNames: exists
            ? s.favoriteNames.filter(n => n !== name)
            : [name, ...s.favoriteNames].slice(0, 60),
        }
      })
      persist()
    },
  }
})

/** 计算连续写作天数 */
export function computeWritingStreak(dailyStats: Record<string, DailyWritingStat>): number {
  let streak = 0
  const cursor = new Date()
  for (let i = 0; i < 365; i++) {
    const key = todayDateKey(cursor)
    const words = dailyStats[key]?.words ?? 0
    if (words > 0) {
      streak++
    } else if (i > 0) {
      break
    }
    cursor.setDate(cursor.getDate() - 1)
  }
  return streak
}

/** 计算实时码字速度（字/小时） */
export function computeTypingSpeed(sessionWords: number, sessionStartedAt: number): number {
  const elapsedHours = Math.max(1 / 60, (Date.now() - sessionStartedAt) / 3_600_000)
  return Math.round(sessionWords / elapsedHours)
}
