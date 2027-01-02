import { ipc } from '../../services/ipc-client'
import { captureProjectSession } from '../project-session-gate'
import { useWriting } from '../../services/agent-writing'
import { sameProjectPathKey } from '../../shared/project-session-context'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { useProjectStore } from '../../stores/project-store'
import { useLayoutStore } from '../../stores/layout-store'
import { useLocaleStore } from '../../stores/locale-store'
import { useEditorStore } from '../../stores/editor-store'
import { navigate } from '../../stores/navigation/navigation-intents'
import { useStageStore } from '../../stores/navigation/stage-store'
import { openBuiltinEditor } from '../../stores/open-builtin-editor'
import { globalEventBus } from '../../shared/event-bus'
import { isProjectSessionCurrent } from '../project-session-gate'
import { chapterLabel } from '../../shared/chapter-label'
import type { Theme } from '../../stores/theme-store'
import type { ProjectData } from '../../shared/ipc-channels'
import ClearProjectDataDialog from '../dialogs/ClearProjectDataDialog'
import { leaveSettingsThen, openProjectFolder } from '../settings/unsaved-settings'
import type { MenuGroupSpec } from '../ui/Menu'
import NewWorkDialog from './library/NewWorkDialog'
import { SETTINGS_PAGES, settingsPageFor } from './settings/settings-pages'
import { preloadStagePages } from './stage-pages'
import StagePalette from './StagePalette'
import { paletteItem, type PaletteItem } from './palette-filter'
import StageSpine from './StageSpine'
import StageTopBar from './StageTopBar'
import StageWorkspace from './StageWorkspace'
import TrashDialog from './trash/TrashDialog'
import { useChapterTrash } from './trash/use-chapter-trash'
import { CHAPTER_PHASE_TEXT, CHAPTER_RUNNING_TEXT, RESOURCE_NAMES, STAGE_NAMES, stageTabName } from './stage-text'
import { refreshStageWork, useLandingPage, useStageView, useStageWorkRefresh, type StageView } from './use-stage-work'
import { useStageShortcuts } from './use-stage-shortcuts'
import { useWriterAssistantStore } from '../../stores/writer-assistant-store'
import { createAndOpenManualChapter } from '../../services/manual-chapter'
import NameGeneratorDialog from '../writer/NameGeneratorDialog'
import GlobalSearchReplaceDialog from '../writer/GlobalSearchReplaceDialog'

type Text = (zh: string, en: string) => string

const backToLibrary = () => leaveSettingsThen(() => useLayoutStore.getState().setSidebarView('home'))
const newBook = () => leaveSettingsThen(() => useLayoutStore.getState().openNewProject())

function crumbsFor(view: StageView, library: boolean, activeName: string | undefined, text: Text): string[] {
  if (library) return []
  const location = view.location
  if (!location) return []
  if (location.kind === 'resource') {
    const pageName = location.page === 'plot' && activeName ? activeName : text(...RESOURCE_NAMES[location.page])
    return [text('蓝图大纲', 'Outline'), pageName]
  }
  const stage = text(...STAGE_NAMES[location.stage])
  if (location.stage === 'manuscript' && location.chapter !== undefined) return [stage, chapterLabel(location.chapter, text)]
  if (location.stage === 'architecture' && activeName && activeName !== stage) return [text('蓝图大纲', 'Outline'), activeName]
  return [stage]
}

/** 这一次打开的作品；同一路径重开会换租约，也算另一次。 */
function openedWork(project: Pick<ProjectData, 'id' | 'sessionLease'> | null): string | null {
  return project ? `${project.id}:${project.sessionLease ?? ''}` : null
}

export default function StageShell({ theme }: { theme: Theme }) {
  const text = useLocaleStore(s => s.text)
  const hasProject = useProjectStore(s => Boolean(s.currentProject))
  const recentProjects = useProjectStore(s => s.recentProjects)
  const home = useLayoutStore(s => s.sidebarView === 'home')
  const library = !hasProject || home
  const focus = useStageStore(s => s.focus) && !library
  const palette = useStageStore(s => s.palette)
  const activeName = useEditorStore(s => {
    const tab = s.tabs.find(candidate => candidate.id === s.activeTabId)
    return tab ? stageTabName(tab, text) : undefined
  })
  const [root, setRoot] = useState<HTMLDivElement | null>(null)
  // 清除生成内容与回收站只对打开它们时的那次作品生效：换了作品就关掉，回收站里的确认框随之作废。
  const work = useProjectStore(s => openedWork(s.currentProject))
  const [clearFor, setClearFor] = useState<string | null>(null)
  const [trashFor, setTrashFor] = useState<string | null>(null)
  // 去了书房就算关掉回收站，回来不再自己弹出。
  if (library && trashFor !== null) setTrashFor(null)
  const view = useStageView()
  const trash = useChapterTrash()
  const writingTheme = useWriterAssistantStore(s => s.writingTheme)

  useEffect(() => globalEventBus.on('OPEN_CHAPTER_TRASH', ({ projectSession }) => {
    if (!isProjectSessionCurrent(projectSession)) return
    useLayoutStore.getState().setSidebarView('project')
    setTrashFor(openedWork(useProjectStore.getState().currentProject))
  }), [])

  useStageWorkRefresh()
  useLandingPage(view)
  useStageShortcuts({ library, focus })

  useEffect(() => {
    if (library && useStageStore.getState().focus) useStageStore.setState({ focus: false })
  }, [library])

  useEffect(() => {
    if (typeof window.requestIdleCallback === 'function' && typeof window.cancelIdleCallback === 'function') {
      const handle = window.requestIdleCallback(preloadStagePages, { timeout: 2000 })
      return () => window.cancelIdleCallback(handle)
    }
    // 部分 macOS WebView 没有空闲回调，延后预加载，避免阻断书架启动。
    const timer = window.setTimeout(preloadStagePages, 2000)
    return () => window.clearTimeout(timer)
  }, [])

  // 设置页属于打开它时的书房或作品；在书房与作品之间切换时收起。
  const settingsOpen = useLayoutStore(s => s.settingsOpen)
  const settingsSection = useLayoutStore(s => settingsPageFor(s.settingsSection))
  const wasLibrary = useRef(library)
  useEffect(() => {
    if (wasLibrary.current !== library && useLayoutStore.getState().settingsOpen) useLayoutStore.getState().closeSettings()
    wasLibrary.current = library
  }, [library])

  const toggleFocus = useCallback(() => useStageStore.setState(state => ({ focus: !state.focus, palette: null })), [])

  const locks = useWriting(s => s.locks)
  const [importWork, setImportWork] = useState<string | null>(null)
  const started = view.chapters.some(ch => ch.phase !== 'todo')
  useEffect(() => {
    let current = true
    const session = captureProjectSession(useProjectStore.getState().currentProject)
    if (session && !started) void ipc.invokeWithProjectSession(session, 'db:can-import-text', session.projectPath)
      .then(ok => { if (current && ok) setImportWork(work) }).catch(() => {})
    return () => { current = false; setImportWork(null) }
  }, [work, started])
  const canImport = !!work && work === importWork && !started
  const workMenu = useMemo<MenuGroupSpec[]>(() => [
    { id: 'work', items: [
      { id: 'library', label: text('回到我的作品', 'Back to library'), onSelect: backToLibrary },
      { id: 'open', label: text('打开其他作品…', 'Open another book…'), onSelect: openProjectFolder },
      { id: 'new', label: text('新建作品…', 'New book…'), onSelect: newBook },
    ] },
    { id: 'files', items: [
      { id: 'import-txt', disabled: !canImport, label: text('导入 TXT / Markdown…', 'Import TXT / Markdown…'), onSelect: () => useLayoutStore.getState().openImportNovel() },
      { id: 'export', label: text('导出作品…', 'Export…'), onSelect: () => useLayoutStore.getState().openExport() },
      { id: 'backup', label: text('项目备份', 'Project backup'), onSelect: () => navigate({ kind: 'settings', section: 'backup' }) },
      { id: 'mcp', label: text('Agent MCP 设置', 'Agent MCP settings'), onSelect: () => navigate({ kind: 'settings', section: 'leekwriter-mcp' }) },
    ] },
    { id: 'danger', tone: 'danger', items: [
      { id: 'clear', label: text('清空作品内容…', 'Clear book content…'), onSelect: () => setClearFor(openedWork(useProjectStore.getState().currentProject)) },
    ] },
  ], [text, canImport])

  const paletteItems = useMemo<PaletteItem[]>(() => {
    const go = view.stages.map(status => paletteItem('stage', {
      id: `stage-${status.stage}`, label: text(...STAGE_NAMES[status.stage]),
      run: () => navigate({ kind: 'stage', stage: status.stage }),
    }))
    const chapters = view.chapters.map(row => paletteItem('chapter', {
      id: `chapter-${row.number}`, chapter: row.number,
      label: row.title ? `${chapterLabel(row.number, text)} · ${row.title}` : chapterLabel(row.number, text),
      meta: text(...(row.running ? CHAPTER_RUNNING_TEXT : CHAPTER_PHASE_TEXT[row.phase])),
      run: () => navigate({ kind: 'chapter', chapterNumber: row.number }),
    }))
    const references = hasProject && !library ? [
      paletteItem('reference', { id: 'characters', label: text('人物关系', 'Characters'), keywords: 'roster characters 角色 人物关系',
        run: () => leaveSettingsThen(() => openBuiltinEditor('character-editor', text('人物关系', 'Characters'), 'character')) }),
      paletteItem('reference', { id: 'resource-threads', label: text('伏笔安排', 'Foreshadowing'), keywords: 'threads foreshadowing 伏笔 线索',
        run: () => leaveSettingsThen(() => openBuiltinEditor('narrative-threads-page', text('伏笔安排', 'Foreshadowing'), 'narrative-thread', 'plans')) }),
      paletteItem('reference', { id: 'resource-plot-tree', label: text('剧情树', 'Plot tree'), keywords: 'plot tree timeline 剧情树',
        run: () => leaveSettingsThen(() => openBuiltinEditor('plot-tree-page', text('剧情树', 'Plot tree'), 'narrative-thread', 'plot-tree')) }),
      paletteItem('reference', { id: 'resource-knowledge', label: text(...RESOURCE_NAMES.knowledge),
        run: () => navigate({ kind: 'resource', page: 'knowledge' }) }),
    ] : []
    const books = recentProjects.filter(book => !locks.some(lock => sameProjectPathKey(book.path, lock.path))).map(project => paletteItem('action', {
      id: `book-${project.path}`, label: text(`打开《${project.name}》`, `Open “${project.name}”`), keywords: project.name,
      run: () => leaveSettingsThen(() => void useProjectStore.getState().openProject(project.path)),
    }))
    const actions = [
      paletteItem('action', { id: 'new', label: text('新建作品', 'New book'), run: newBook }),
      paletteItem('action', { id: 'open', label: text('打开作品', 'Open a book'), run: openProjectFolder }),
      paletteItem('action', { id: 'name-gen', label: text('随机取名器', 'Name generator'), keywords: 'name 取名 角色', run: () => useWriterAssistantStore.getState().setNameGenOpen(true) }),
      ...(hasProject ? [
        paletteItem('action', { id: 'global-search', label: text('全文查找与跨章批量替换（含角色改名）', 'Global search & batch replace'), keywords: 'search replace rename 查找 替换 改名 正则 regex', run: () => useWriterAssistantStore.getState().setGlobalSearchOpen(true) }),
        paletteItem('action', { id: 'new-chapter', label: text('新建章节并开写', 'New chapter'), keywords: 'chapter 新建 章节', run: () => void createAndOpenManualChapter() }),
        ...(canImport ? [paletteItem('action', { id: 'import-txt', label: text('导入 TXT / Markdown 原稿', 'Import TXT / Markdown'), keywords: 'txt md markdown import 导入', run: () => useLayoutStore.getState().openImportNovel() })] : []),
        paletteItem('action', { id: 'nutstore', label: text('同步坚果云', 'Sync with Nutstore'), keywords: 'nutstore jianguoyun sync 坚果云 同步', run: () => navigate({ kind: 'settings', section: 'nutstore' }) }),
        paletteItem('action', { id: 'library', label: text('回到我的作品', 'Back to library'), run: backToLibrary }),
        paletteItem('action', { id: 'export', label: text('导出作品', 'Export'), run: () => useLayoutStore.getState().openExport() }),
        paletteItem('action', { id: 'backup', label: text('项目备份', 'Project backup'), run: () => navigate({ kind: 'settings', section: 'backup' }) }),
      ] : []),
      ...(hasProject && !library ? [paletteItem('action', { id: 'focus', label: text('沉浸写作', 'Focus mode'), run: toggleFocus })] : []),
      paletteItem('action', { id: 'mcp', label: text('Agent MCP 设置', 'Agent MCP settings'), keywords: 'mcp agent', run: () => navigate({ kind: 'settings', section: 'leekwriter-mcp' }) }),
      paletteItem('action', { id: 'settings', label: text('设置', 'Settings'), run: () => navigate({ kind: 'settings', section: 'appearance' }) }),
    ]
    return [...go, ...chapters, ...references, ...actions, ...(library ? books : [])]
  }, [view.stages, view.chapters, hasProject, library, text, toggleFocus, recentProjects, locks, canImport])

  const settingsName = SETTINGS_PAGES.find(page => page.id === settingsPageFor(settingsSection))?.name
  const crumbs = settingsOpen && settingsName ? [text('设置', 'Settings'), text(...settingsName)] : crumbsFor(view, library, activeName, text)
  const focusChapter = view.location?.kind === 'stage' ? view.location.chapter : undefined
  const focusRow = view.chapters.find(row => row.number === focusChapter)
  const focusTitle = focusRow ? { chapter: focusRow.number, title: focusRow.title || chapterLabel(focusRow.number, text) } : { title: activeName ?? '' }

  return (
    <div
      ref={setRoot}
      className="paper-ink stage-shell"
      data-theme={theme}
      data-writing-theme={writingTheme}
      data-shell-presentation="stage"
      data-focus={focus || undefined}
      data-library={library || undefined}
    >
      <StageTopBar
        crumbs={crumbs}
        library={library}
        focus={focus}
        focusTitle={focusTitle}
        workMenu={workMenu}
        onToggleFocus={toggleFocus}
      />
      <div className="stage-frame">
        {!library && !focus && (
          <StageSpine
            canImport={canImport}
            stages={view.stages}
            chapters={view.chapters}
            location={view.location}
            settingsOpen={settingsOpen}
            onStage={stage => navigate({ kind: 'stage', stage })}
            onChapter={chapterNumber => navigate({ kind: 'chapter', chapterNumber })}
            onResource={page => navigate({ kind: 'resource', page })}
            onSettings={() => navigate({ kind: 'settings', section: 'appearance' })}
            trashCount={trash ? trash.entries.length + trash.damaged.length : 0}
            onTrash={() => setTrashFor(work)}
          />
        )}
        <StageWorkspace library={library} focus={focus} />
      </div>
      <StagePalette mode={palette} items={paletteItems} container={root} onClose={() => useStageStore.setState({ palette: null })} />
      <ClearProjectDataDialog open={clearFor !== null && clearFor === work} onClose={() => setClearFor(null)} onCleared={() => refreshStageWork(text)} />
      <NewWorkDialog />
      <NameGeneratorDialog />
      <GlobalSearchReplaceDialog />
      {!library && trash && <TrashDialog key={work} open={trashFor !== null && trashFor === work} onOpenChange={open => setTrashFor(open ? work : null)} trash={trash} />}
    </div>
  )
}
