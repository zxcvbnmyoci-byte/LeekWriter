import { loadNotes } from './services/writer-notes'
import { receiveWriting } from './services/agent-writing'
import { useEffect } from 'react'
import { useThemeStore } from './stores/theme-store'
import { useWriterAssistantStore } from './stores/writer-assistant-store'
import { useLayoutStore } from './stores/layout-store'
import { navigate } from './stores/navigation/navigation-intents'
import { useProjectStore } from './stores/project-store'
import { useLocaleStore } from './stores/locale-store'
import { ipc } from './services/ipc-client'
import { useWindowCloseGuard } from './components/layout/use-window-close-guard'
import ExportDialog from './components/dialogs/ExportDialog'
import ImportTxtDialog from './components/writer/ImportTxtDialog'
import { leaveSettingsThen, openProjectFolder } from './components/settings/unsaved-settings'
import StageRoot from './components/stage/StageRoot'
import StageShell from './components/stage/StageShell'
import { globalEventBus } from './shared/event-bus'
import {
  projectSessionContextFromProject,
  sameProjectSessionContext,
} from './shared/project-session-context'
import { handleLeekWriterMcpChange } from './services/leekwriter-mcp-renderer'
import { getAutoNextChapterPrefill, type NextChapterBlueprint } from './services/auto-next-chapter'

/** 主应用：作家助手风格工作台（保留 MCP 能力，去除内置 AI 接入），以及全局对话框与快捷键。 */
export default function App() {
  const initTheme = useThemeStore((s) => s.initTheme)
  const resolvedTheme = useThemeStore((s) => s.resolvedTheme)
  const initLocale = useLocaleStore((s) => s.init)
  const exportOpen = useLayoutStore(s => s.exportOpen)
  const closeExport = useLayoutStore(s => s.closeExport)
  const importLease = useProjectStore(s => s.currentProject?.sessionLease)
  useEffect(() => {
    void loadNotes(projectSessionContextFromProject(useProjectStore.getState().currentProject))
  }, [importLease])
  const importNovelOpen = useLayoutStore(s => s.importNovelOpen)
  const closeImportNovel = useLayoutStore(s => s.closeImportNovel)
  const loadRecentProjects = useProjectStore((s) => s.loadRecentProjects)
  const exitGuard = useWindowCloseGuard()

  // 初始化：主题 + 最近项目 + 缩放级别
  useEffect(() => {
    initLocale()
    initTheme()
    const savedWritingTheme = useWriterAssistantStore.getState().writingTheme
    if (savedWritingTheme === 'dark') useThemeStore.getState().setTheme('dark')
    loadRecentProjects()
    // 初始化 ProjectService — 注册全局事件监听（生命周期与 App 一致）
    import('./services/project-service').then(({ initProjectService }) => {
      initProjectService()
    }).catch(e => console.warn('[ProjectService] 初始化失败:', e))

    const unsubAutoOpenNextChapter = globalEventBus.on('FINALIZE_COMPLETE', ({
      chapterNumber,
      projectSession,
      source,
    }) => {
      void (async () => {
        try {
          if (source === 'batch') return
          const isCurrentProjectSession = () => sameProjectSessionContext(
            projectSession,
            projectSessionContextFromProject(useProjectStore.getState().currentProject),
          )
          if (!isCurrentProjectSession()) return
          const config = await ipc.invoke('config:get')
          if (!isCurrentProjectSession()) return
          if (!config.autoOpenNextChapterAfterFinalize) return

          const nextChapterNumber = chapterNumber + 1
          const [blueprint, existingDraft] = await Promise.all([
            ipc.invokeWithProjectSession(
              projectSession,
              'db:blueprint-get',
              nextChapterNumber,
              projectSession.projectPath,
            ),
            ipc.invokeWithProjectSession(
              projectSession,
              'db:draft-get-latest',
              nextChapterNumber,
              projectSession.projectPath,
            ),
          ])
          if (!isCurrentProjectSession()) return
          const prefill = getAutoNextChapterPrefill(
            true,
            chapterNumber,
            blueprint as NextChapterBlueprint | null,
            existingDraft !== null,
          )
          if (prefill) navigate({ kind: 'chapter', chapterNumber: nextChapterNumber, write: prefill })
        } catch (error) {
          console.warn('[AutoNextChapter] 无法打开下一章创作窗口:', error)
        }
      })()
    })

    return () => {
      // App 卸载时销毁 ProjectService（开发环境 HMR 时会触发）
      import('./services/project-service').then(({ disposeProjectService }) => {
        disposeProjectService()
      }).catch(() => {})
      unsubAutoOpenNextChapter()
    }
  }, [initLocale, initTheme, loadRecentProjects])

  useEffect(() => {
    // Changes may arrive out of order from different bridges. Always read the full shelf.
    let generation = 0
    let shelfTimer: ReturnType<typeof setTimeout> | undefined
    const refresh = () => {
      const request = ++generation
      void ipc.invoke('leekwriter-mcp:lock').then(locks => {
        if (request === generation && Array.isArray(locks)) return receiveWriting(locks)
      }).catch(console.error)
    }
    const off = ipc.on('project:leekwriter-mcp-change', change => {
      if (change.resource !== 'writing') return handleLeekWriterMcpChange(change)
      // Batch shelf/cover reloads during bursts, while keeping handoffs immediate.
      if ((change.created || !change.lock) && !shelfTimer) {
        shelfTimer = setTimeout(() => {
          shelfTimer = undefined
          void useProjectStore.getState().loadRecentProjects().catch(console.error)
        }, 150)
      }
      refresh()
    })
    if (ipc.isElectron) refresh()
    return () => { generation++; clearTimeout(shelfTimer); off() }
  }, [])

  useEffect(() => {
    if (!ipc.isElectron) return
    void ipc.invoke('project:smoke-open-request').then(async (request) => {
      if (!request) return
      const opened = await useProjectStore.getState().openProject(request.projectPath)
      // i18n-exempt: 烟测打开只在测试驱动发起，失败只进控制台日志
      if (!opened) throw new Error('烟测项目打开失败')
      const confirmed = await ipc.invoke('project:smoke-open-confirm', request.projectPath)
      // i18n-exempt: 同上，只进控制台日志
      if (!confirmed.success) throw new Error(confirmed.error || '烟测项目确认失败')
    }).catch(error => console.error('[SmokeProjectOpen]', error))
  }, [])

  // 全局快捷键: Cmd+N 新建项目，Cmd+O 打开项目，Cmd+= / Cmd+- / Cmd+0 缩放
  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      const mod = e.metaKey || e.ctrlKey
      if (!mod) return
      if (e.key === 'n' || e.key === 'N') {
        e.preventDefault()
        leaveSettingsThen(() => useLayoutStore.getState().openNewProject())
      } else if (e.key === 'o' || e.key === 'O') {
        e.preventDefault()
        openProjectFolder()
      } else if (e.key === '=' || e.key === '+') {
        e.preventDefault()
        useThemeStore.getState().zoomIn()
      } else if (e.key === '-') {
        e.preventDefault()
        useThemeStore.getState().zoomOut()
      } else if (e.key === '0') {
        e.preventDefault()
        useThemeStore.getState().zoomReset()
      }
    }
    window.addEventListener('keydown', handleKeyDown)
    return () => window.removeEventListener('keydown', handleKeyDown)
  }, [])

  const globalDialogs = (
    <>
      <ImportTxtDialog key={importLease}
        open={importNovelOpen}
        onClose={closeImportNovel}
      />
      <ExportDialog
        isOpen={exportOpen}
        onClose={closeExport}
      />
    </>
  )

  return (
    <>
      <StageRoot theme={resolvedTheme} exitGuard={exitGuard}>
        <StageShell theme={resolvedTheme} />
        {globalDialogs}
      </StageRoot>
    </>
  )
}
