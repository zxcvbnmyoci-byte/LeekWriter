import { useEffect, useState } from 'react'
import { PenLine } from 'lucide-react'
import { createAndOpenManualChapter } from '../../../services/manual-chapter'
import type { EditorTab } from '../../../stores/editor-store'
import { useLocaleStore } from '../../../stores/locale-store'
import { useStageStore } from '../../../stores/navigation/stage-store'
import { openBuiltinEditor } from '../../../stores/open-builtin-editor'
import { useProjectStore } from '../../../stores/project-store'
import { captureProjectSession } from '../../project-session-gate'
import { Button } from '../../ui/Button'
import { Notice } from '../../ui/Notice'
import { useStageView } from '../use-stage-work'
import { openDraftInChapterView, swapChapterTab } from './chapter-tab-routing'
import ChapterHead from './ChapterHead'
import DeletionCleanupNotices from './DeletionCleanupNotices'
import ReplacementImpactNotices from './ReplacementImpactNotices'
import { useChapterBlueprint } from './use-chapter-blueprint'
import { pluralEn } from '../../../shared/plural-en'

/**
 * 待写章的单章视图：展示本章细纲，提供「创建空白草稿并开始写作」按钮。
 */
export default function ChapterPlan({ tab, chapterNumber, projectKey }: { tab: EditorTab; chapterNumber: number; projectKey: string }) {
  const text = useLocaleStore(s => s.text)
  const locale = useLocaleStore(s => s.locale)
  const focus = useStageStore(s => s.focus)
  const wordsPerChapter = useProjectStore(s => s.currentProject?.novelConfig.wordsPerChapter)
  const { blueprint, failed: blueprintFailed, reload: reloadBlueprint } = useChapterBlueprint(chapterNumber, projectKey)
  const { chapters } = useStageView()
  const [creating, setCreating] = useState(false)
  const row = chapters.find(candidate => candidate.number === chapterNumber)
  const draft = row?.draft ?? null
  const hasPlan = blueprint && (
    blueprint.characters?.length || [blueprint.purpose, blueprint.keyEvents, blueprint.notes,
      blueprint.userGuidance, blueprint.suspenseHook].some(field => field?.trim())
    || (blueprint.role?.trim() && blueprint.role !== '发展')
  )

  useEffect(() => {
    const session = captureProjectSession(useProjectStore.getState().currentProject)
    if (!draft || !session) return
    void swapChapterTab(tab.id, () => openDraftInChapterView(draft, row?.title ?? '', session))
  }, [draft, row?.title, tab.id])

  const editBlueprint = () => openBuiltinEditor('chapter-card-editor', text('章节细纲', 'Chapter blueprint'), 'chapter-card', undefined, chapterNumber)
  const target = wordsPerChapter && wordsPerChapter > 0 ? wordsPerChapter.toLocaleString(locale) : null

  const handleStartWriting = async () => {
    setCreating(true)
    try {
      await createAndOpenManualChapter({
        chapterNumber,
        title: blueprint?.title ?? row?.title ?? '',
        ensureBlueprint: true,
      })
    } finally {
      setCreating(false)
    }
  }

  return (
    <div className="stage-ch" data-focus={focus || undefined}>
      <div className="stage-ch-scroll">
        <article className="stage-ch-page">
          <ChapterHead
            chapterNumber={chapterNumber}
            role={blueprint?.role}
            title={blueprint?.title ?? row?.title ?? ''}
            step={0}
            focus={focus}
            version={(
              <span className="stage-ch-version stage-ch-version-chip">
                {target ? text(`尚无草稿 · 目标 ${target} 字`, `No draft yet · target ${target} ${pluralEn(wordsPerChapter ?? 0, 'word')}`) : text('尚无草稿', 'No draft yet')}
              </span>
            )}
          />
          <div className="stage-ch-actions">
            <Button variant="primary" disabled={creating} onClick={() => void handleStartWriting()}>
              <PenLine size={15} aria-hidden="true" />
              {creating ? text('正在创建草稿…', 'Creating draft…') : text('开始写作本章', 'Start writing chapter')}
            </Button>
            <span className="stage-ch-hint">
              {text('可以直接写正文，也可以请 Agent 起草。', 'Start writing or ask your Agent for a draft.')}
            </span>
          </div>
          <div className="stage-ch-notices">
            <DeletionCleanupNotices projectKey={projectKey} chapterNumber={chapterNumber} />
            <ReplacementImpactNotices projectKey={projectKey} chapterNumber={chapterNumber} showOwn={false} />
            {blueprintFailed && (
              <Notice
                tone="warn"
                title={text('读取本章细纲失败', 'Could not read this chapter’s blueprint')}
                actions={<Button variant="secondary" size="sm" onClick={reloadBlueprint}>{text('重新读取', 'Read again')}</Button>}
              >
                {text('你仍可以直接点击上方「开始写作本章」开始码字。', 'You can still start writing directly using the button above.')}
              </Notice>
            )}
          </div>
          {blueprint && Boolean(hasPlan) && (
            <section className="stage-ch-plan" aria-label={text('本章细纲', 'Chapter plan')}>
              <div className="stage-ch-plan-head">
                <h2 className="stage-ch-plan-title">{text('本章细纲', 'Chapter plan')}</h2>
                <Button variant="text" size="sm" onClick={editBlueprint}>{text('编辑细纲', 'Edit plan')}</Button>
              </div>
              <dl className="stage-ch-plan-grid">
                {blueprint.role?.trim() && <><dt>{text('定位', 'Role')}</dt><dd>{blueprint.role}</dd></>}
                {blueprint.characters?.length > 0 && <>
                  <dt>{text('出场角色', 'Characters')}</dt>
                  <dd><span className="stage-ch-chips">{blueprint.characters.map(name => <span key={name} className="stage-ch-chip">{name}</span>)}</span></dd>
                </>}
                {blueprint.purpose?.trim() && <><dt>{text('本章目的', 'Purpose')}</dt><dd>{blueprint.purpose}</dd></>}
                {blueprint.notes?.trim() && <><dt>{text('细纲', 'Plan')}</dt><dd>{blueprint.notes}</dd></>}
                {blueprint.keyEvents?.trim() && blueprint.keyEvents !== blueprint.notes && <><dt>{text('关键事件', 'Key events')}</dt><dd>{blueprint.keyEvents}</dd></>}
                {blueprint.suspenseHook?.trim() && <><dt>{text('悬念', 'Hook')}</dt><dd>{blueprint.suspenseHook}</dd></>}
                {blueprint.userGuidance?.trim() && <><dt>{text('作者指导', 'Author guidance')}</dt><dd>{blueprint.userGuidance}</dd></>}
              </dl>
            </section>
          )}
        </article>
      </div>
    </div>
  )
}
