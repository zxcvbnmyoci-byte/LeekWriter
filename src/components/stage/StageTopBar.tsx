import { Check, ChevronDown, CircleDashed, Maximize2, Minimize2, Minus, PanelRight, Search, Settings, Square, X } from 'lucide-react'
import { ipc } from '../../services/ipc-client'
import { APP_BRAND } from '../../shared/brand'
import { useEditorStore } from '../../stores/editor-store'
import { countUnsavedEditorItemsForProject } from '../../stores/editor-unsaved'
import { useLayoutStore } from '../../stores/layout-store'
import { useLocaleStore } from '../../stores/locale-store'
import { navigate } from '../../stores/navigation/navigation-intents'
import { useStageStore } from '../../stores/navigation/stage-store'
import { useProjectStore } from '../../stores/project-store'
import { useWriterAssistantStore, type WritingTheme } from '../../stores/writer-assistant-store'
import { Button } from '../ui/Button'
import { Menu, type MenuGroupSpec } from '../ui/Menu'
import { commandLabel } from './shortcut-keys'

const THEME_SWATCHES: readonly { id: WritingTheme; zh: string; en: string }[] = [
  { id: 'light', zh: '默认白', en: 'Light' },
  { id: 'green', zh: '护眼绿', en: 'Eye-care Green' },
  { id: 'parchment', zh: '羊皮纸', en: 'Parchment' },
  { id: 'dark', zh: '夜间黑', en: 'Dark' },
]


interface StageTopBarProps {
  /** 位置面包屑，最后一项为当前页。 */
  crumbs: readonly string[]
  library: boolean
  focus: boolean
  /** 沉浸写作时左侧显示的当前页：正文章节显示章号与章名，其余显示标签名。 */
  focusTitle: { chapter?: number; title: string }
  workMenu: readonly MenuGroupSpec[]
  onToggleFocus: () => void
}

function WindowControls() {
  const text = useLocaleStore(s => s.text)
  return (
    <div className="stage-window-controls">
      <button type="button" aria-label={text('最小化', 'Minimize')} onClick={() => void ipc.invoke('window:minimize')}>
        <Minus size={14} aria-hidden="true" />
      </button>
      <button type="button" aria-label={text('最大化', 'Maximize')} onClick={() => void ipc.invoke('window:toggle-maximize')}>
        <Square size={12} aria-hidden="true" />
      </button>
      <button type="button" className="stage-window-close" aria-label={text('关闭', 'Close')} onClick={() => void ipc.invoke('window:close')}>
        <X size={14} aria-hidden="true" />
      </button>
    </div>
  )
}

export default function StageTopBar({ crumbs, library, focus, focusTitle, workMenu, onToggleFocus }: StageTopBarProps) {
  const text = useLocaleStore(s => s.text)
  const projectName = useProjectStore(s => s.currentProject?.name)
  const projectPath = useProjectStore(s => s.currentProject?.path)
  const dirty = useEditorStore(s => Boolean(projectPath) && countUnsavedEditorItemsForProject(s.tabs, s.draftLedgers, projectPath!) > 0)
  const writingTheme = useWriterAssistantStore(s => s.writingTheme)
  const setWritingTheme = useWriterAssistantStore(s => s.setWritingTheme)
  const drawerOpen = useWriterAssistantStore(s => s.drawerOpen)
  const toggleDrawer = useWriterAssistantStore(s => s.toggleDrawer)
  const settingsOpen = useLayoutStore(s => s.settingsOpen)

  // Tauri’s deep region includes layout spacers and labels, excluding interactive controls.
  if (focus) {
    return (
      <header className="stage-topbar" data-focus="true" data-tauri-drag-region="deep">
        {focusTitle.chapter !== undefined && <span className="stage-focus-no">{focusTitle.chapter}</span>}
        <span className="stage-focus-title">{focusTitle.title}</span>
        <span className="stage-topbar-gap" />
        <Button variant="secondary" size="sm" aria-label={text('退出沉浸写作', 'Exit focus mode')} onClick={onToggleFocus}>
          <Minimize2 size={13} aria-hidden="true" />
          {text('退出沉浸', 'Exit focus')}
          <kbd>Esc</kbd>
        </Button>
        <WindowControls />
      </header>
    )
  }

  return (
    <header className="stage-topbar" data-tauri-drag-region="deep">
      <span className="stage-brand" aria-hidden="true" />
      {library || !projectName
        ? <span className="stage-work-title">{text(APP_BRAND.zhName, APP_BRAND.enName)}</span>
        : (
          <Menu
            label={text(`《${projectName}》作品菜单`, `“${projectName}” menu`)}
            trigger={{ className: 'stage-work-title', content: <><span className="stage-work-name" title={projectName}>{projectName}</span><ChevronDown size={14} aria-hidden="true" /></> }}
            groups={workMenu}
          />
        )}
      {crumbs.length > 0 && (
        <nav className="stage-crumbs" aria-label={text('位置', 'Location')}>
          {crumbs.map((crumb, index) => (
            <span key={`${index}-${crumb}`} className="stage-crumb" aria-current={index === crumbs.length - 1 ? 'page' : undefined}>{crumb}</span>
          ))}
        </nav>
      )}
      <div className="stage-topbar-center">
        <button type="button" className="stage-search" onClick={() => useStageStore.setState({ palette: 'commands' })}>
          <Search size={14} aria-hidden="true" />
          <span className="stage-search-hint">{library
            ? text('搜索作品，或打开文件夹', 'Search books, or open a folder')
            : text('搜索章节、角色，或跳转到任意阶段', 'Search chapters and characters, or jump to any stage')}</span>
          <kbd>{commandLabel('k')}</kbd>
        </button>
      </div>
      <div className="wa-theme-swatches" role="group" aria-label={text('写作主题', 'Writing theme')}>
        {THEME_SWATCHES.map(opt => (
          <button
            key={opt.id}
            type="button"
            className="wa-swatch"
            data-theme-opt={opt.id}
            aria-label={text(opt.zh, opt.en)}
            title={text(opt.zh, opt.en)}
            aria-pressed={writingTheme === opt.id}
            onClick={() => setWritingTheme(opt.id)}
          />
        ))}
      </div>
      <button
        type="button"
        className="wa-top-tool"
        data-active={settingsOpen || undefined}
        aria-label={text('设置', 'Settings')}
        title={text('设置', 'Settings')}
        onClick={() => navigate({ kind: 'settings', section: 'appearance' })}
      >
        <Settings size={13} aria-hidden="true" />
        {text('设置', 'Settings')}
      </button>
      {!library && (
        <span className="stage-saved" data-dirty={dirty || undefined} role="status">
          {dirty ? <CircleDashed size={13} aria-hidden="true" /> : <Check size={13} aria-hidden="true" />}
          {dirty ? text('未保存', 'Unsaved') : text('已保存', 'Saved')}
        </span>
      )}
      {!library && (
        <button
          type="button"
          className="wa-top-tool"
          data-active={drawerOpen || undefined}
          aria-label={text('切换右侧工具栏', 'Toggle Writer Assistant panel')}
          title={text('灵感/排版/辅助/检测/统计', 'Notes / Format / Assist / Check / Stats')}
          onClick={() => toggleDrawer()}
        >
          <PanelRight size={15} aria-hidden="true" />
        </button>
      )}
      {!library && (
        <Button variant="icon" size="sm" aria-label={text('进入沉浸写作', 'Enter focus mode')} onClick={onToggleFocus}>
          <Maximize2 size={15} aria-hidden="true" />
        </Button>
      )}
      <WindowControls />
    </header>
  )
}
