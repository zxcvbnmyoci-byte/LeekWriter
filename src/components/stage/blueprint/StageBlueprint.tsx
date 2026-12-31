import { useEffect, useMemo, useState } from 'react'
import { BookMarked, BookOpen, Copy, MoreHorizontal, PenLine, Plus } from 'lucide-react'
import { createAndOpenManualChapter } from '../../../services/manual-chapter'
import { saveChapterBlueprint } from '../../../services/workflows/directory-workflow'
import { chapterLabel } from '../../../shared/chapter-label'
import { buildCodexEntries, collectMentionedCodex, formatCodexSummaryMarkdown } from '../../../shared/codex'
import { useCharacterStore } from '../../../stores/character-store'
import { currentInterfaceLocale, useLocaleStore } from '../../../stores/locale-store'
import { useProjectStore } from '../../../stores/project-store'
import { useChapterBlueprints } from '../../editor/use-chapter-blueprints'
import { captureProjectSession, isProjectSessionPath } from '../../project-session-gate'
import { Button } from '../../ui/Button'
import { DangerConfirm } from '../../ui/DangerConfirm'
import { EmptyState } from '../../ui/EmptyState'
import { Menu } from '../../ui/Menu'
import { toast } from '../../ui/Toast'
import { useStageView } from '../use-stage-work'
import BlueprintContinuityNotices from './BlueprintContinuityNotices'
import { useBlueprintContinuityNotice } from './use-blueprint-continuity-notice'
import { pluralEn } from '../../../shared/plural-en'
import CreativeVariantsWorkbench from '../../writer/CreativeVariantsWorkbench'
import CodexHoverCard, { type CodexHoverAnchor } from '../../writer/CodexHoverCard'

type Ask =
  | { kind: 'delete'; chapterNumber: number }
  | { kind: 'clear' }

/**
 * 章节细纲阶段：左侧栏「章节细纲」提供章节目录，主区域专注「细纲定稿 + 细纲 1–4」对比精选与定稿。
 * 定稿后同步写回当前章节的细纲记录，供正文页右侧辅助栏与外部 Agent（MCP）直接读取。
 */
export default function StageBlueprint({ projectKey, initialChapterNumber, selectRequest }: {
  projectKey: string
  initialChapterNumber?: number
  selectRequest?: number
}) {
  const text = useLocaleStore(s => s.text)
  const continuity = useBlueprintContinuityNotice()
  const plan = useChapterBlueprints({ projectKey, initialChapterNumber, selectRequest, onSaved: (session, saved) => void continuity.check(session, saved), onExternalRefresh: continuity.clear })
  const { chapters } = useStageView()
  const rows = useMemo(() => new Map(chapters.map(row => [row.number, row])), [chapters])
  const [ask, setAsk] = useState<Ask | null>(null)
  const [creatingDraft, setCreatingDraft] = useState(false)
  const [blueprintVariantMode, setBlueprintVariantMode] = useState<'chapter' | 'book'>('chapter')
  const [codexAnchor, setCodexAnchor] = useState<CodexHoverAnchor | null>(null)
  const characters = useCharacterStore(s => s.characters)
  const charactersLoaded = useCharacterStore(s => s.loaded)
  const charactersProjectKey = useCharacterStore(s => s.dataProjectKey)
  const worldSetting = useProjectStore(s => s.currentProject?.novelConfig.worldSetting)
  const goldenFinger = useProjectStore(s => s.currentProject?.novelConfig.goldenFinger)

  useEffect(() => {
    if (!projectKey) return
    if (charactersLoaded && charactersProjectKey === projectKey) return
    void useCharacterStore.getState().load(projectKey)
  }, [projectKey, charactersLoaded, charactersProjectKey])

  const codexEntries = useMemo(
    () => buildCodexEntries(characters, { worldSetting, goldenFinger }),
    [characters, worldSetting, goldenFinger],
  )

  const count = plan.blueprints.length
  const selected = plan.selected
  const activeChapterNumber = plan.selectedChapter ?? selected?.chapterNumber ?? chapters[0]?.number
  const activeRow = activeChapterNumber !== undefined ? rows.get(activeChapterNumber) : undefined
  const activeTitle = selected?.title || activeRow?.title || (activeChapterNumber !== undefined ? chapterLabel(activeChapterNumber, text) : '')
  const deleting = ask?.kind === 'delete' ? ask.chapterNumber : null

  // 「已记下」和它的撤销只属于当前这一章，换章后不再显示。
  const { clearExempted } = continuity
  useEffect(() => { clearExempted() }, [clearExempted, activeChapterNumber])

  const startManualDraft = async (chapterNumber: number, title?: string) => {
    setCreatingDraft(true)
    try {
      await createAndOpenManualChapter({ chapterNumber, title, ensureBlueprint: true })
    } finally {
      setCreatingDraft(false)
    }
  }

  // 只有第一次读取（含换作品）才整页换成读取中；之后的重新加载保留页面、打开的弹层与对话框，作者的输入不丢。
  if (plan.loading && !plan.projectDataReady) {
    return <div className="stage-bp-loading" role="status">{text('正在读取章节细纲…', 'Loading chapter blueprints…')}</div>
  }

  if (!plan.projectMatches) {
    return (
      <EmptyState
        icon={<BookOpen aria-hidden />}
        heading={text('这个标签属于另一部作品', 'This tab belongs to another book')}
        description={text('切回原来的作品后继续编辑细纲。', 'Switch back to that book to keep editing its blueprints.')}
        action={null}
      />
    )
  }

  const addChapterButton = (
    <Button
      variant={activeChapterNumber !== undefined && !activeRow?.draft ? 'secondary' : 'primary'}
      disabled={!plan.projectDataReady || plan.saving}
      onClick={plan.addChapter}
    >
      <Plus size={15} aria-hidden />{text('新建细纲章节', 'New chapter plan')}
    </Button>
  )

  return (
    <div className="stage-bp" aria-busy={plan.loading}>
      <header className="stage-bp-head">
        <div className="stage-bp-heading">
          <h1 className="stage-bp-h1">
            {activeChapterNumber !== undefined
              ? /^(?:第\s*\d+\s*章|chapter\s*\d+)$/i.test(activeTitle.trim())
                ? chapterLabel(activeChapterNumber, text)
                : text(`第 ${activeChapterNumber} 章 · ${activeTitle}`, `Ch. ${activeChapterNumber} · ${activeTitle}`)
              : text('逐章细纲规划', 'Chapter blueprints')}
          </h1>
        </div>
        <div className="stage-bp-actions">
          <Menu
            label={text('更多细纲操作', 'More blueprint actions')}
            icon={<MoreHorizontal size={16} aria-hidden />}
            align="end"
            groups={[
              { id: 'edit', items: [
                { id: 'add', label: text('新建细纲章节', 'New chapter plan'), onSelect: plan.addChapter,
                  disabled: !plan.projectDataReady || plan.saving },
                { id: 'reload', label: text('重新加载细纲', 'Reload blueprints'), onSelect: () => void plan.reload() },
              ] },
              { id: 'danger', tone: 'danger', label: text('危险', 'Danger'), items: [
                ...(selected ? [{ id: 'delete-current', label: text(`删除第 ${selected.chapterNumber} 章细纲…`, `Delete ch. ${selected.chapterNumber} blueprint…`), onSelect: () => setAsk({ kind: 'delete', chapterNumber: selected.chapterNumber }), disabled: plan.saving }] : []),
                { id: 'clear', label: text('清空全部细纲…', 'Clear all blueprints…'), onSelect: () => setAsk({ kind: 'clear' }),
                  disabled: plan.saving || count === 0 || !plan.projectDataReady },
              ] },
            ]}
          />
          {addChapterButton}
          {activeChapterNumber !== undefined && !activeRow?.draft && (
            <Button
              variant="primary"
              disabled={creatingDraft}
              onClick={() => void startManualDraft(activeChapterNumber, activeTitle)}
            >
              <PenLine size={15} aria-hidden />{text(`开写第 ${activeChapterNumber} 章`, `Write chapter ${activeChapterNumber}`)}
            </Button>
          )}
        </div>
      </header>

      {plan.loadFailed && (
        <p className="stage-dialog-hint" role="alert">
          {text('细纲读取失败，请重试。', 'Could not load chapter plans.')}
          <Button variant="text" size="sm" onClick={() => void plan.reload()}>{text('重新加载', 'Retry')}</Button>
        </p>
      )}

      {selected && <BlueprintContinuityNotices chapterNumber={selected.chapterNumber} notice={continuity} />}

      {plan.projectDataReady && (() => {
        const useChapterScope = blueprintVariantMode === 'chapter' && activeChapterNumber !== undefined
        const variantScopeKey = useChapterScope && activeChapterNumber !== undefined ? `chapter:${activeChapterNumber}` : 'book'
        const variantScopeLabel = useChapterScope && activeChapterNumber !== undefined
          ? text(`第 ${activeChapterNumber} 章`, `Ch. ${activeChapterNumber}`)
          : text('全书细纲', 'Book-wide')
        const seedContent = useChapterScope && selected
          ? [selected.notes, selected.keyEvents, selected.purpose].find(item => item?.trim()) ?? ''
          : ''
        const blueprintCodexText = [
          selected?.title,
          selected?.purpose,
          selected?.keyEvents,
          selected?.notes,
          ...(selected?.characters ?? []),
        ].filter(Boolean).join('\n')
        const blueprintMentions = collectMentionedCodex(blueprintCodexText, codexEntries)
        return (
          <div className="wa-bp-variants-wrap">
            {activeChapterNumber !== undefined && (
              <div className="wa-bp-scope-switch" role="group" aria-label={text('细纲范围', 'Blueprint scope')}>
                <button
                  type="button"
                  className="wa-editor-bar-btn"
                  data-active={useChapterScope || undefined}
                  onClick={() => setBlueprintVariantMode('chapter')}
                >
                  {text(`第 ${activeChapterNumber} 章细纲`, `Ch. ${activeChapterNumber} blueprint`)}
                </button>
                <button
                  type="button"
                  className="wa-editor-bar-btn"
                  data-active={!useChapterScope || undefined}
                  onClick={() => setBlueprintVariantMode('book')}
                >
                  {text('全书细纲', 'Book-wide blueprint')}
                </button>
              </div>
            )}
            <CreativeVariantsWorkbench
              kind="blueprint"
              scopeKey={variantScopeKey}
              scopeLabel={variantScopeLabel}
              projectKey={projectKey}
              initialSeedContent={seedContent}
              rows={14}
              onFinalized={async (finalContent) => {
                if (!useChapterScope || activeChapterNumber === undefined) return
                if (selected) {
                  plan.updateField('notes', finalContent)
                  if (!selected.keyEvents.trim()) {
                    plan.updateField('keyEvents', finalContent)
                  }
                  await plan.saveOne()
                  return
                }
                const session = captureProjectSession(useProjectStore.getState().currentProject)
                if (!session || !isProjectSessionPath(session, projectKey)) return
                await saveChapterBlueprint({
                  chapterNumber: activeChapterNumber,
                  title: activeTitle || chapterLabel(activeChapterNumber, text),
                  role: '',
                  purpose: '',
                  keyEvents: finalContent,
                  characters: [],
                  suspenseHook: '',
                  userGuidance: '',
                  notes: finalContent,
                  notesUpdatedAt: new Date().toISOString(),
                }, session.projectPath, session, currentInterfaceLocale())
                await plan.reload()
              }}
            />
            {blueprintMentions.length > 0 && (
              <div className="wa-codex-strip" aria-label={text('本章细纲涉及设定词条', 'Blueprint Codex entries')}>
                <span className="wa-codex-strip-label">
                  <BookMarked size={12} aria-hidden="true" />
                  {text('本章涉及设定', 'Chapter Codex')}
                </span>
                <div className="wa-codex-strip-chips">
                  {blueprintMentions.map(({ entry, count: mentionCount }) => (
                    <button
                      key={entry.id}
                      type="button"
                      className="wa-codex-chip"
                      data-cat={entry.category}
                      onClick={(e) => {
                        const rect = e.currentTarget.getBoundingClientRect()
                        setCodexAnchor({
                          entry,
                          top: rect.top,
                          bottom: rect.bottom,
                          left: rect.left,
                          pinned: true,
                        })
                      }}
                    >
                      <span>{entry.name}</span>
                      {mentionCount > 1 && <small>×{mentionCount}</small>}
                    </button>
                  ))}
                </div>
                <button
                  type="button"
                  className="wa-mini-btn"
                  onClick={async () => {
                    try {
                      await navigator.clipboard.writeText(formatCodexSummaryMarkdown(activeChapterNumber, blueprintMentions))
                      toast.success(text(`已复制 ${blueprintMentions.length} 条设定摘要`, `Copied ${blueprintMentions.length} Codex entries`))
                    } catch {
                      toast.error(text('复制失败，请重试', 'Could not copy. Try again.'))
                    }
                  }}
                >
                  <Copy size={11} aria-hidden="true" />
                  {text('复制摘要', 'Copy Codex')}
                </button>
              </div>
            )}
          </div>
        )
      })()}

      <CodexHoverCard
        anchor={codexAnchor}
        onMouseEnter={() => undefined}
        onMouseLeave={() => undefined}
        onClose={() => setCodexAnchor(null)}
      />

      <DangerConfirm
        open={ask?.kind === 'clear'}
        onOpenChange={open => { if (!open) setAsk(null) }}
        title={text('清空全部细纲？', 'Clear all blueprints?')}
        consequence={text(`将删除全部 ${count} 章细纲。草稿与正文章节会保留。`, `The ${count} chapter ${pluralEn(count, 'blueprint')} will be deleted. Drafts and manuscript chapters remain.`)}
        recoverability={text('清空后无法恢复。想留底请先在设置的「项目备份」里导出存档。', 'This cannot be undone. Export an archive from Project backup in Settings first if you may need them.')}
        confirmLabel={text('清空全部', 'Clear all')}
        cancelLabel={text('取消', 'Cancel')}
        onConfirm={() => void plan.clearAll()}
      />
      <DangerConfirm
        open={deleting !== null}
        onOpenChange={open => { if (!open) setAsk(null) }}
        title={text(`删除第 ${deleting ?? ''} 章细纲？`, `Delete the chapter ${deleting ?? ''} blueprint?`)}
        consequence={text('只删除这一章的细纲，草稿与正文保留。', 'Only this chapter’s blueprint is deleted. Drafts and manuscript text remain.')}
        recoverability={text('删除后无法恢复。', 'This cannot be undone.')}
        confirmLabel={text('删除细纲', 'Delete plan')}
        cancelLabel={text('取消', 'Cancel')}
        onConfirm={() => { if (deleting !== null) void plan.deleteChapter(deleting) }}
      />
    </div>
  )
}
