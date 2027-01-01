import { useEffect, useLayoutEffect, useRef, type ReactNode } from 'react'
import { ArrowLeft } from 'lucide-react'
import { useLayoutStore, type SettingsSection } from '../../../stores/layout-store'
import { useLocaleStore } from '../../../stores/locale-store'
import ProjectBackupPanel from '../../backups/ProjectBackupPanel'
import { leaveSettings, settleSettingsLeave, useSettingsLeave, useSettingsLeaveHost } from '../../settings/unsaved-settings'
import { Button } from '../../ui/Button'
import { DangerConfirm } from '../../ui/DangerConfirm'
import { ErrorBoundary } from '../../ErrorBoundary'
import { isComposing, isModalOpen } from '../shortcut-keys'
import AboutSection from './AboutSection'
import AppearanceSection from './AppearanceSection'
import LeekWriterMcpSection from './LeekWriterMcpSection'
import { SETTINGS_GROUPS, SETTINGS_PAGES, settingsPageFor, type SettingsPageSpec } from './settings-pages'

function SettingsLink({ spec, current }: { spec: SettingsPageSpec; current: SettingsSection }) {
  const text = useLocaleStore(s => s.text)
  return (
    <button
      type="button"
      className="stage-set-link"
      aria-current={spec.id === settingsPageFor(current) ? 'page' : undefined}
      onClick={() => { if (spec.id !== current) leaveSettings(() => useLayoutStore.setState({ settingsSection: spec.id })) }}
    >
      <span className={spec.id === 'leekwriter-mcp' ? 'stage-set-link-name stage-set-feature' : 'stage-set-link-name'}>{text(...spec.name)}</span>
    </button>
  )
}

function PageHeader({ page, action }: { page: SettingsSection; action?: ReactNode }) {
  const text = useLocaleStore(s => s.text)
  const spec = SETTINGS_PAGES.find(candidate => candidate.id === page) ?? SETTINGS_PAGES[0]
  return (
    <header className="stage-set-head">
      <div className="stage-set-head-text">
        <div className="stage-set-titleline">
          <h1 className={page === 'leekwriter-mcp' ? 'stage-set-title stage-set-feature' : 'stage-set-title'}>{text(...spec.name)}</h1>
        </div>
        <p className="stage-set-lede">{text(...spec.lede)}</p>
      </div>
      {action}
    </header>
  )
}

function PageBody({ page }: { page: SettingsSection }) {
  switch (page) {
    case 'leekwriter-mcp':
      return <><PageHeader page={page} /><LeekWriterMcpSection /></>
    case 'appearance':
      return <><PageHeader page={page} /><AppearanceSection /></>
    case 'backup':
      return (
        <>
          <PageHeader page={page} />
          <div className="stage-set-legacy space-y-5">
            <ProjectBackupPanel provider="local" />
            <div data-nutstore-section>
              <ProjectBackupPanel provider="nutstore" />
            </div>
          </div>
        </>
      )
    case 'about':
      return <><PageHeader page={page} /><AboutSection /></>
    default:
      return <><PageHeader page="appearance" /><AppearanceSection /></>
  }
}

const close = () => leaveSettings(() => useLayoutStore.getState().closeSettings())

const TEXT_INPUT_TYPES = new Set(['text', 'search', 'email', 'url', 'password', 'number', 'tel'])

/** 打字的地方的 Esc 属于输入（撤销联想、清空搜索），不关闭设置页；下拉框、开关、复选框、按钮上的 Esc 照常关闭。 */
const isTyping = (target: EventTarget | null) =>
  target instanceof HTMLElement && (target.isContentEditable || target instanceof HTMLTextAreaElement
    || (target instanceof HTMLInputElement && TEXT_INPUT_TYPES.has(target.type)))

/**
 * 设置页：左侧按常用、高级、其他分组，右侧是当前一页。占满内容面板，书房与作品里都能打开；
 * 「返回」或 Esc 回到打开前的页面，有没保存的输入时先确认。当前分区记在 layout-store，书房与作品之间切换重挂后仍停在原处。
 */
export default function StageSettings({ library }: { library: boolean }) {
  const text = useLocaleStore(s => s.text)
  const section = useLayoutStore(s => s.settingsSection)
  const page = settingsPageFor(section)
  const pendingLeave = useSettingsLeave(s => s.pending)
  useSettingsLeaveHost()
  const bodyRef = useRef<HTMLDivElement>(null)

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== 'Escape' || event.defaultPrevented || isComposing(event) || isModalOpen() || isTyping(event.target)) return
      event.preventDefault()
      close()
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [])

  useLayoutEffect(() => {
    if (section === 'nutstore') {
      bodyRef.current?.querySelector('[data-nutstore-section]')?.scrollIntoView({ block: 'start' })
    } else {
      bodyRef.current?.scrollTo({ top: 0 })
    }
  }, [section])

  return (
    <div className="stage-settings">
      <nav className="stage-set-nav" aria-label={text('设置分组', 'Settings sections')}>
        <Button variant="text" size="sm" className="stage-set-back" onClick={close}>
          <ArrowLeft size={14} aria-hidden="true" />
          {library ? text('返回书房', 'Back to library') : text('返回作品', 'Back to the book')}
        </Button>
        <p className="stage-set-nav-title">{text('设置', 'Settings')}</p>
        {SETTINGS_GROUPS.map(group => (
          <div key={group.id} className="stage-set-group" role="group" aria-label={text(...group.name)}>
            <p className="stage-set-group-label" aria-hidden="true">{text(...group.name)}</p>
            {group.pages.map(spec => <SettingsLink key={spec.id} spec={spec} current={section} />)}
          </div>
        ))}
      </nav>
      <div className="stage-set-body" ref={bodyRef}>
        <div className="stage-set-inner">
          <ErrorBoundary key={page} fallbackLabel={text('设置页渲染失败', 'Settings failed to render')}>
            <PageBody page={page} />
          </ErrorBoundary>
        </div>
      </div>
      <DangerConfirm
        open={pendingLeave !== null}
        onOpenChange={open => { if (!open) settleSettingsLeave(false) }}
        title={text('放弃未保存的修改？', 'Discard unsaved changes?')}
        consequence={text('这一页有还没保存的修改，离开后会丢失。', 'This page has changes that are not saved yet. Leaving discards them.')}
        recoverability={text('丢弃后无法恢复。想保留就选「继续编辑」，先保存再离开。', 'This cannot be undone. Choose “Keep editing” and save first to keep them.')}
        confirmLabel={text('放弃修改', 'Discard changes')}
        cancelLabel={text('继续编辑', 'Keep editing')}
        onConfirm={() => settleSettingsLeave(true)}
      />
    </div>
  )
}
