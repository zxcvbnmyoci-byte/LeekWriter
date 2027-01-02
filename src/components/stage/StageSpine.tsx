import Introduction from './Introduction'
import { saveBookExtra } from '../../services/book-extras'
import { toast } from '../ui/Toast'
import { useCallback, useMemo, useState } from 'react'
import {
  ArrowUp,
  Bookmark,
  BookOpen,
  ChevronDown,
  ChevronRight,
  CloudUpload,
  FileUp,
  Download,
  GitBranch,
  Layers,
  Library,
  Pencil,
  Plus,
  SlidersHorizontal,
  Trash2,
  Users,
} from 'lucide-react'
import { createAndOpenManualChapter } from '../../services/manual-chapter'
import { chapterLabel } from '../../shared/chapter-label'
import {
  DEFAULT_CHAPTERS_PER_VOLUME,
  formatVolumeHeading,
  formatVolumeStats,
  groupChaptersByVolume,
  volumeIndexForChapter,
} from '../../shared/chapter-volumes'
import { useEditorStore } from '../../stores/editor-store'
import { useLayoutStore } from '../../stores/layout-store'
import { useLocaleStore } from '../../stores/locale-store'
import { openBuiltinEditor } from '../../stores/open-builtin-editor'
import { navigate, type ResourcePage, type WorkStage } from '../../stores/navigation/navigation-intents'
import type { ChapterRow, StageLocation, StageStatus } from '../../stores/navigation/stage-progress'
import { useProjectStore } from '../../stores/project-store'
import { useWriterAssistantStore } from '../../stores/writer-assistant-store'
import { leaveSettingsThen } from '../settings/unsaved-settings'
import { CHAPTER_PHASE_TEXT, CHAPTER_RUNNING_TEXT } from './stage-text'

type SidebarTab = 'chapters' | 'blueprint' | 'outline-blueprint'

const EMPTY_VOLUME_TITLES: Readonly<Record<number, string>> = {}

interface StageSpineProps {
  stages: readonly StageStatus[]
  chapters: readonly ChapterRow[]
  location: StageLocation | null
  onStage: (stage: WorkStage) => void
  onChapter: (chapterNumber: number) => void
  onResource: (page: ResourcePage) => void
  canImport?: boolean
  settingsOpen?: boolean
  onSettings?: () => void
  trashCount?: number
  onTrash?: () => void
}

/**
 * 作家助手风格左侧栏（主流程：蓝图大纲 → 章节细纲 → 章节正文草稿与定稿）：
 * - 「章节正文」：正文草稿与定稿章节列表 + 新建章节 / 导出 / 同步坚果云 + 导入 + 回收站
 * - 「章节细纲」：点击直达逐章细纲规划，侧栏展示章节细纲目录
 * - 「蓝图大纲」：合并大纲与辅助资料（作品设定、大纲构架、人物关系、伏笔、剧情树、本地资料库）
 */
export default function StageSpine({
  chapters,
  canImport,
  location: activeLocation,
  settingsOpen,
  onStage,
  onChapter,
  onResource,
  trashCount = 0,
  onTrash,
}: StageSpineProps) {
  const location = settingsOpen ? null : activeLocation
  const text = useLocaleStore(s => s.text)
  const activeTab = useEditorStore(s => s.tabs.find(item => item.id === s.activeTabId) ?? null)
  const activeTabType = activeTab?.type ?? null
  const isCharacterPage = !settingsOpen && activeTabType === 'character'
  const isThreadsPage = !settingsOpen && activeTabType === 'narrative-thread' && activeTab?.narrativeThreadView === 'plans'
  const isPlotTreePage = !settingsOpen && activeTabType === 'narrative-thread' && activeTab?.narrativeThreadView !== 'plans'
  const currentStage = location?.kind === 'stage' ? location.stage : null
  const currentChapter = location?.kind === 'stage' ? location.chapter : undefined
  const currentRow = useCallback((row: HTMLButtonElement | null) => {
    row?.scrollIntoView({ block: 'nearest' })
  }, [])

  const [tab, setTab] = useState<SidebarTab>('chapters')
  const [query, setQuery] = useState('')
  const [creating, setCreating] = useState(false)
  const [volumeOpenOverrides, setVolumeOpenOverrides] = useState<Record<string, boolean>>({})
  const [editingVolume, setEditingVolume] = useState<number | null>(null)
  const [volumeTitleDraft, setVolumeTitleDraft] = useState('')

  const projectKey = useProjectStore(s => s.currentProject?.path) ?? '__default__'
  const legacyTitles = useWriterAssistantStore(s => s.volumeTitlesByProject[projectKey] ?? EMPTY_VOLUME_TITLES)


  const book = useProjectStore(s => s.currentProject)
  const volumeTitles = book?.bookExtras?.volumeTitles ?? legacyTitles
  const introduction = book?.bookExtras?.introduction
  const showIntroduction = introduction && text('导言', 'Introduction').toLowerCase().includes(query.trim().toLowerCase())
  const filteredChapters = useMemo(() => {
    const q = query.trim().toLowerCase()
    if (!q) return chapters
    return chapters.filter(ch => {
      const numStr = String(ch.number)
      const title = (ch.title ?? '').toLowerCase()
      return numStr.includes(q) || title.includes(q)
    })
  }, [chapters, query])

  const volumeGroups = useMemo(
    () => groupChaptersByVolume(filteredChapters, volumeTitles, DEFAULT_CHAPTERS_PER_VOLUME),
    [filteredChapters, volumeTitles],
  )

  const activeVolumeIndex = currentChapter !== undefined
    ? volumeIndexForChapter(currentChapter, DEFAULT_CHAPTERS_PER_VOLUME)
    : volumeGroups.at(-1)?.volumeIndex ?? 1

  const isVolumeExpanded = (volumeIndex: number): boolean => {
    if (query.trim().length > 0) return true
    const key = `${projectKey}:${tab}:${volumeIndex}`
    const override = volumeOpenOverrides[key]
    if (override !== undefined) return override
    if (volumeGroups.length <= 1) return true
    return volumeIndex === activeVolumeIndex
  }

  const toggleVolume = (volumeIndex: number) => {
    const key = `${projectKey}:${tab}:${volumeIndex}`
    const next = !isVolumeExpanded(volumeIndex)
    setVolumeOpenOverrides(prev => ({ ...prev, [key]: next }))
  }

  const startEditVolume = (volumeIndex: number, currentTitle: string) => {
    setEditingVolume(volumeIndex)
    setVolumeTitleDraft(currentTitle)
  }

  const commitVolumeTitle = (volumeIndex: number) => {
    const titles = { ...volumeTitles }
    if (volumeTitleDraft.trim()) titles[volumeIndex] = volumeTitleDraft.trim()
    else delete titles[volumeIndex]
    void saveBookExtra(book, 'volumeTitles', titles).then(ok => {
      if (!ok) toast.error(text('卷名未写入作品文件，请重试。', 'Could not save the volume title. Please retry.'))
    })
    setEditingVolume(null)
  }

  const renderVolumeList = (listMode: 'chapters' | 'blueprint') => (
    <div className="wa-volume-list" role="list" aria-label={listMode === 'chapters' ? text('章节目录', 'Chapter list') : text('章节细纲目录', 'Chapter blueprint list')}>
      {volumeGroups.map(group => {
        const expanded = isVolumeExpanded(group.volumeIndex)
        const heading = formatVolumeHeading(group.volumeIndex, group.startChapter, group.endChapter, group.customTitle, text)
        const stats = formatVolumeStats(group.chapters.length, group.totalWords, text)
        const isEditing = editingVolume === group.volumeIndex
        return (
          <section key={group.volumeIndex} className="wa-volume-group" role="listitem">
            <div className="wa-volume-head">
              {isEditing ? (
                <input
                  type="text"
                  className="wa-volume-rename-input"
                  value={volumeTitleDraft}
                  placeholder={text('输入卷名，如：九世初醒', 'Volume name, e.g. Awakening')}
                  aria-label={text('编辑分卷名称', 'Edit volume name')}
                  autoFocus
                  onChange={e => setVolumeTitleDraft(e.target.value)}
                  onBlur={() => commitVolumeTitle(group.volumeIndex)}
                  onKeyDown={e => {
                    if (e.key === 'Enter') {
                      e.preventDefault()
                      commitVolumeTitle(group.volumeIndex)
                    } else if (e.key === 'Escape') {
                      e.preventDefault()
                      setEditingVolume(null)
                    }
                  }}
                />
              ) : (
                <>
                  <button
                    type="button"
                    className="wa-volume-toggle"
                    aria-expanded={expanded}
                    onClick={() => toggleVolume(group.volumeIndex)}
                  >
                    {expanded
                      ? <ChevronDown size={13} className="wa-volume-chevron" aria-hidden="true" />
                      : <ChevronRight size={13} className="wa-volume-chevron" aria-hidden="true" />}
                    <span className="wa-volume-name" title={heading}>{heading}</span>
                    <span className="wa-volume-stats">{stats}</span>
                  </button>
                  <button
                    type="button"
                    className="wa-volume-edit-btn"
                    title={text('自定义卷名', 'Rename volume')}
                    aria-label={text(`重命名${heading}`, `Rename ${heading}`)}
                    onClick={() => startEditVolume(group.volumeIndex, group.customTitle)}
                  >
                    <Pencil size={11} aria-hidden="true" />
                  </button>
                </>
              )}
            </div>
            {expanded && (
              <ol className="wa-volume-chapters">
                {group.chapters.map(chapter => {
                  if (listMode === 'chapters') {
                    const current = currentStage === 'manuscript' && chapter.number === currentChapter
                    const phaseLabel = text(...(chapter.running ? CHAPTER_RUNNING_TEXT : CHAPTER_PHASE_TEXT[chapter.phase]))
                    return (
                      <li key={chapter.number}>
                        <button
                          ref={current ? currentRow : undefined}
                          type="button"
                          className="wa-chapter-item"
                          aria-current={current ? 'page' : undefined}
                          onClick={() => onChapter(chapter.number)}
                        >
                          <span className="wa-chapter-num">{String(chapter.number).padStart(2, '0')}</span>
                          <span className="wa-chapter-title">{chapter.title || chapterLabel(chapter.number, text)}</span>
                          <span className="wa-chapter-badge" data-phase={chapter.phase === 'final' ? 'final' : chapter.phase === 'todo' ? 'todo' : 'draft'}>
                            {phaseLabel}
                          </span>
                        </button>
                      </li>
                    )
                  }
                  return (
                    <li key={chapter.number}>
                      <button
                        type="button"
                        className="wa-chapter-item"
                        aria-current={currentStage === 'blueprint' && chapter.number === currentChapter ? 'page' : undefined}
                        onClick={() => leaveSettingsThen(() => openBuiltinEditor('chapter-card-editor', text('章节细纲', 'Chapter blueprint'), 'chapter-card', undefined, chapter.number))}
                      >
                        <span className="wa-chapter-num">{String(chapter.number).padStart(2, '0')}</span>
                        <span className="wa-chapter-title">{chapter.title || chapterLabel(chapter.number, text)}</span>
                      </button>
                    </li>
                  )
                })}
              </ol>
            )}
          </section>
        )
      })}
    </div>
  )

  const handleCreateChapter = async () => {
    setCreating(true)
    try {
      await createAndOpenManualChapter()
    } finally {
      setCreating(false)
    }
  }

  return (
    <nav className="wa-sidebar" aria-label={text('作家助手作品导航', 'Book navigation')}>
      <div className="wa-sidebar-tabs" role="tablist">
        <button
          type="button"
          role="tab"
          className="wa-sidebar-tab"
          aria-selected={tab === 'chapters'}
          onClick={() => setTab('chapters')}
        >
          {text('章节正文', 'Manuscript')}
        </button>
        <button
          type="button"
          role="tab"
          className="wa-sidebar-tab"
          aria-selected={tab === 'blueprint'}
          onClick={() => {
            setTab('blueprint')
            onStage('blueprint')
          }}
        >
          {text('章节细纲', 'Blueprints')}
        </button>
        <button
          type="button"
          role="tab"
          className="wa-sidebar-tab"
          aria-selected={tab === 'outline-blueprint'}
          onClick={() => setTab('outline-blueprint')}
        >
          {text('蓝图大纲', 'Outline')}
        </button>
      </div>

      {tab === 'chapters' && (
        <>
          <div className="wa-chapter-actions">
            <button
              type="button"
              className="wa-action-btn wa-action-btn--primary"
              disabled={creating}
              title={text('新建章节并开始写作', 'Create a new chapter')}
              onClick={() => void handleCreateChapter()}
            >
              <Plus size={12} aria-hidden="true" />
              <span>{creating ? text('创建中…', 'Creating…') : text('新建章节', 'New')}</span>
            </button>
            <button
              type="button"
              className="wa-action-btn"
              title={text('导出 TXT 或 Markdown', 'Export TXT or Markdown')}
              onClick={() => useLayoutStore.getState().openExport()}
            >
              <Download size={12} aria-hidden="true" />
              <span>{text('导出', 'Export')}</span>
            </button>
            <button
              type="button"
              className="wa-action-btn"
              title={text('同步到坚果云或恢复云端版本', 'Sync with Nutstore WebDAV')}
              onClick={() => navigate({ kind: 'settings', section: 'nutstore' })}
            >
              <CloudUpload size={12} aria-hidden="true" />
              <span>{text('同步坚果云', 'Nutstore')}</span>
            </button>
          </div>
          {canImport && (
            <button
              type="button"
              className="wa-import-entry-btn"
              title={text('导入单个 TXT 或 Markdown 原稿，仅在开始创作正文前可用', 'Import a single TXT or Markdown file before the first draft')}
              onClick={() => useLayoutStore.getState().openImportNovel()}
            >
              <FileUp size={12} aria-hidden="true" />
              <span>{text('导入单个 TXT / Markdown 原稿', 'Import TXT / Markdown')}</span>
            </button>
          )}

          <div className="wa-chapter-controls">
            <input
              type="search"
              className="wa-chapter-search"
              placeholder={text(`搜索章节（共 ${chapters.length} 章）…`, `Search ${chapters.length} ${chapters.length === 1 ? 'chapter' : 'chapters'}…`)}
              value={query}
              onChange={e => setQuery(e.target.value)}
            />
          </div>

          {book && introduction && showIntroduction && (
            <Introduction key={book.sessionLease} book={book} content={introduction.content} />
          )}
          {filteredChapters.length > 0 ? renderVolumeList('chapters') : !showIntroduction && (
            <ol className="wa-chapter-list" aria-label={text('章节目录', 'Chapter list')}>
              <li className="wa-chapter-empty">
                {chapters.length === 0
                  ? text('还没有章节，点击上方「新建章节」立即开始码字。', 'No chapters yet. Click New Chapter to start writing.')
                  : text('没有匹配的章节。', 'No matching chapters.')}
              </li>
            </ol>
          )}

        </>
      )}

      {tab === 'blueprint' && (
        <>
          <div className="wa-chapter-controls">
            <input
              type="search"
              className="wa-chapter-search"
              placeholder={text(`搜索章节细纲（共 ${chapters.length} 章）…`, `Search ${chapters.length} ${chapters.length === 1 ? 'blueprint' : 'blueprints'}…`)}
              value={query}
              onChange={e => setQuery(e.target.value)}
            />
          </div>
          {filteredChapters.length === 0 ? (
            <ol className="wa-chapter-list" aria-label={text('章节细纲目录', 'Chapter blueprint list')}>
              <li className="wa-chapter-empty">
                {chapters.length === 0 ? (
                  <button type="button" className="stage-row" onClick={() => onStage('blueprint')}>
                    <BookOpen className="stage-row-icon" size={15} aria-hidden="true" />
                    <span className="stage-row-label">{text('前往新建第一章细纲', 'Create first chapter blueprint')}</span>
                  </button>
                ) : text('没有匹配的章节细纲。', 'No matching chapter blueprints.')}
              </li>
            </ol>
          ) : renderVolumeList('blueprint')}
        </>
      )}

      {tab === 'outline-blueprint' && (
        <div className="wa-outline-panel">
          <ul className="stage-resources">
            <li>
              <button type="button" className="stage-row" aria-current={currentStage === 'setup' ? 'page' : undefined} onClick={() => onStage('setup')}>
                <SlidersHorizontal className="stage-row-icon" size={16} aria-hidden="true" />
                <span className="stage-row-label">{text('作品设定', 'Book setup')}</span>
              </button>
            </li>
            <li>
              <button type="button" className="stage-row" aria-current={currentStage === 'architecture' && !isCharacterPage ? 'page' : undefined} onClick={() => onStage('architecture')}>
                <Layers className="stage-row-icon" size={16} aria-hidden="true" />
                <span className="stage-row-label">{text('大纲构架', 'Outline structure')}</span>
              </button>
            </li>
            <li>
              <button
                type="button"
                className="stage-row"
                aria-current={isCharacterPage ? 'page' : undefined}
                onClick={() => leaveSettingsThen(() => openBuiltinEditor('character-editor', text('人物关系', 'Characters'), 'character'))}
              >
                <Users className="stage-row-icon" size={16} aria-hidden="true" />
                <span className="stage-row-label">{text('人物关系', 'Characters')}</span>
              </button>
            </li>
            <li>
              <button
                type="button"
                className="stage-row"
                aria-current={isThreadsPage ? 'page' : undefined}
                onClick={() => leaveSettingsThen(() => openBuiltinEditor('narrative-threads-page', text('伏笔安排', 'Foreshadowing'), 'narrative-thread', 'plans'))}
              >
                <Bookmark className="stage-row-icon" size={16} aria-hidden="true" />
                <span className="stage-row-label">{text('伏笔安排', 'Foreshadowing')}</span>
              </button>
            </li>
            <li>
              <button
                type="button"
                className="stage-row"
                aria-current={isPlotTreePage ? 'page' : undefined}
                onClick={() => leaveSettingsThen(() => openBuiltinEditor('plot-tree-page', text('剧情树', 'Plot tree'), 'narrative-thread', 'plot-tree'))}
              >
                <GitBranch className="stage-row-icon" size={16} aria-hidden="true" />
                <span className="stage-row-label">{text('剧情树', 'Plot tree')}</span>
              </button>
            </li>
            <li>
              <button type="button" className="stage-row" aria-current={location?.kind === 'resource' && location.page === 'knowledge' ? 'page' : undefined} onClick={() => onResource('knowledge')}>
                <Library className="stage-row-icon" size={16} aria-hidden="true" />
                <span className="stage-row-label">{text('本地资料库', 'Knowledge Base')}</span>
              </button>
            </li>
          </ul>

          <div className="wa-outline-guide" role="note" aria-label={text('蓝图大纲使用说明', 'Outline workflow guide')}>
            <div className="wa-outline-guide-arrow">
              <ArrowUp size={17} aria-hidden="true" />
              <span>{text('上方栏位填写与创作说明', 'Guide for sections above')}</span>
            </div>
            <p>
              {text(
                '建议先让 AI 起草设定和大纲，再让AI写细纲，然后是正文，最后满意后定稿。每一步都与AI充分讨论、修改，再逐章打磨。连载时让AI实时更新人物关系和伏笔安排。剧情树与本地资料库则按需使用。这样AI写作时每章动笔前查阅设定、前文和伏笔，定稿后更新变化，有助于解决AI写作上下文遗忘和吃设定的痛点。',
                'Start by having AI draft the book setup and outline, then chapter blueprints, then prose, and finalize once satisfied. Discuss, revise, and polish each step together. Keep characters and foreshadowing updated as you serialize, and use the plot tree and knowledge base as needed so AI checks context before writing and updates changes after finalizing—preventing context loss and continuity drift.',
              )}
            </p>
            <p className="wa-outline-guide-tip">
              {text(
                '也可以直接对 Agent 说「开启许愿模式，从零写一本书」。设定和大纲都可留空。章节直接写入正文，满意后再定稿。还可以让 Agent 同时写多本书。',
                'Ask your Agent to start a book in Wish mode. Planning is optional. Chapters go straight into the manuscript. Finalize when ready. Your Agent can work on several books at once.',
              )}
            </p>
          </div>
        </div>
      )}

      {trashCount > 0 && onTrash && (
        <button type="button" className="stage-chapter" aria-haspopup="dialog" onClick={onTrash}>
          <Trash2 size={14} strokeWidth={1.75} aria-hidden="true" />
          <span className="stage-chapter-title">{text(`回收站（${trashCount}）`, `Trash (${trashCount})`)}</span>
        </button>
      )}
    </nav>
  )
}
