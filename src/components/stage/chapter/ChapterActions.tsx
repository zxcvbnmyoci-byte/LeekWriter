import { useCallback, useEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { BadgeCheck, History, MoreHorizontal, PencilLine, Save } from 'lucide-react'
import type { ReviewCycleProjection } from '../../../shared/review-cycle'
import type { RevisionEntry } from '../../../services/draft-index'
import { reopenFinalizedChapter } from '../../../services/chapter-reopen'
import type { HumanConfirmedReviewSnapshot } from '../../../shared/human-confirmed-review'
import { chapterLabel } from '../../../shared/chapter-label'
import { isOpenReopenDraft } from '../../../shared/chapter-reopen'
import { globalEventBus } from '../../../shared/event-bus'
import { displayedErrorMessage } from '../../../i18n/app-errors'
import { countDraftUnits } from '../../../shared/draft-units'
import { useEditorStore, type EditorTab } from '../../../stores/editor-store'
import { currentInterfaceLocale, useLocaleStore } from '../../../stores/locale-store'
import { navigate } from '../../../stores/navigation/navigation-intents'
import { openChapterPlan } from '../../../stores/navigation/stage-navigation'
import { useStageStore } from '../../../stores/navigation/stage-store'
import { deriveChapters, type ChapterFacts } from '../../../stores/navigation/stage-progress'
import { fetchChapterDrafts, useDraftStore } from '../../../stores/draft-store'
import { useProjectStore } from '../../../stores/project-store'
import { useReviewChecklist } from '../../editor/review-checklist'
import type { AnnotationRevision } from '../../editor/CodeMirrorEditor'
import type { useDraftActions } from '../../editor/use-draft-actions'
import { deleteDraftVersion } from '../../panels/sidebar/draft-deletion'
import { deleteFinalizedChapter } from '../../panels/sidebar/finalized-chapter-deletion'
import { captureProjectSession, isProjectSessionCurrent } from '../../project-session-gate'
import { Button } from '../../ui/Button'
import { DangerConfirm } from '../../ui/DangerConfirm'
import { Menu, type MenuGroupSpec } from '../../ui/Menu'
import { Notice } from '../../ui/Notice'
import { toast } from '../../ui/Toast'
import { InkDialog } from '../InkDialog'
import { commandLabel } from '../shortcut-keys'
import { useStageView } from '../use-stage-work'
import { openDraftInChapterView, swapChapterTab } from './chapter-tab-routing'
import type { ChapterStage } from './chapter-lifecycle'
import MergeView from './MergeView'
import { ReplacementImpactPreview } from './ReplacementImpactNotices'
import ReviewSheet from './ReviewSheet'
import { useReplacementImpactPreview } from './use-replacement-impacts'

type DraftActions = ReturnType<typeof useDraftActions>

interface LatestReview {
  report: string
  reviewId: number
  snapshot: HumanConfirmedReviewSnapshot | null
  cycle: ReviewCycleProjection | null
}

type Ask = 'finalize' | 'delete' | 'discard' | 'reopen' | null

/**
 * 章节动作条（纯本地写作版：保留保存、定稿、重新打开、版本历史、复制正文、删除以及 MCP 审修结果查看，移除内置 AI 审稿/修稿）。
 */
export default function ChapterActions({ sheetSlot, tab, stage, chapterNumber, title, draft, facts, review, focus, annotation, switching, whileSwitching }: {
  sheetSlot: HTMLDivElement | null
  tab: EditorTab
  stage: ChapterStage
  chapterNumber: number
  title: string
  draft: DraftActions
  facts: ChapterFacts | undefined
  review: LatestReview | null
  focus: boolean
  annotation: AnnotationRevision | null
  switching: boolean
  whileSwitching: (run: () => Promise<void>) => Promise<void>
}) {
  const text = useLocaleStore(s => s.text)
  const locale = useLocaleStore(s => s.locale)
  const { chapters } = useStageView()
  const filePath = tab.filePath!
  const projectKey = tab.projectKey!
  const meta = draft.meta!
  const checklist = useReviewChecklist({
    reportText: review?.report ?? '',
    draftPath: filePath,
    chapterNumber,
    chapterDir: `ai-novel://draft/ch${chapterNumber}`,
    reviewId: review?.reviewId,
    projectKey,
    initialSnapshot: review?.snapshot ?? null,
    cycle: review?.cycle ?? null,
  })
  const [ask, setAsk] = useState<Ask>(null)
  const [mergeLater, setMergeLater] = useState(false)

  const reviewSheet = useStageStore(s => s.sheet?.kind === 'review' && s.sheet.filePath === filePath)
  const sheetOpen = Boolean(review) && !focus && reviewSheet
  const setSheet = (open: boolean) => {
    if (open) useStageStore.setState({ sheet: { kind: 'review', filePath } })
    else if (useStageStore.getState().sheet?.kind === 'review') useStageStore.setState({ sheet: null })
  }
  const busy = draft.isChapterBusy || switching
  const annotating = annotation !== null
  const reviseLocked = busy || annotating
  const lockHint = annotating ? (
    <>
      {text('批注修改还在等你处理，换稿会冲掉它。先接受或取消批注修改。', 'Your annotation edits are still pending. Accept or cancel them first.')}
      {annotation.reveal && <Button variant="text" size="sm" onClick={annotation.reveal}>{text('回到预览', 'Back to preview')}</Button>}
    </>
  ) : switching ? text('正在切换稿件…', 'Switching drafts…') : null
  const pending = draft.pendingRevisions.find(revision => revision.id === facts?.mergeable.at(-1))
  const stale = draft.pendingRevisions.filter(revision => facts?.stale.some(entry => entry.id === revision.id))
  const staleReasons = new Set(facts?.stale.map(entry => entry.reason))
  const [opened, setOpened] = useState<RevisionEntry | null>(null)
  const versionLabel = text(`草稿 v${meta.version}`, `Draft v${meta.version}`)
  const editable = stage === 'draft' || stage === 'reviewed' || stage === 'merge' || stage === 'revised'
  const reopening = editable && isOpenReopenDraft(meta)
  const preview = useReplacementImpactPreview(meta.id, tab.content ?? '', ask === 'finalize' && reopening)
  const openReopenDraft = useDraftStore(s => stage === 'final' ? s.draftsByChapter[chapterNumber]?.find(isOpenReopenDraft) : undefined)
  const olderDraft = useDraftStore(s => editable && !reopening && (s.draftsByChapter[chapterNumber]?.some(candidate => candidate.status === 'finalized') ?? false))
  const finalizeLocked = !draft.canFinalize || olderDraft || switching
  const finalizeHint = olderDraft ? text('先以这一稿重新打开本章', 'Reopen the chapter with this draft first') : null

  const { mergeData, openPendingRevision } = draft
  const openRevision = useCallback((revision: RevisionEntry) => {
    setOpened(revision)
    void openPendingRevision(revision)
  }, [openPendingRevision])
  const autoOpened = useRef<number | null>(null)
  useEffect(() => {
    if (annotating && pending) autoOpened.current = pending.id
  }, [annotating, pending])
  useEffect(() => {
    if (stage !== 'merge' || !pending || switching || mergeData || mergeLater || autoOpened.current === pending.id) return
    autoOpened.current = pending.id
    openRevision(pending)
  }, [stage, pending, switching, mergeData, mergeLater, openRevision])

  const deleteThisDraft = () => whileSwitching(async () => {
    const project = useProjectStore.getState().currentProject
    const displayName = `${chapterLabel(chapterNumber, text)} v${meta.version}`
    const doneMessage = reopening ? text(`已放弃修改，${chapterLabel(chapterNumber, text)}回到原定稿`, `Changes discarded. ${chapterLabel(chapterNumber, text)} is back to its final.`) : undefined
    if (!await deleteDraftVersion({ draft: meta, displayName, projectKey, project, doneMessage })) return
    const session = captureProjectSession(useProjectStore.getState().currentProject)
    if (!session) return
    const [row] = deriveChapters({
      blueprints: [{ chapterNumber, title }],
      drafts: { [chapterNumber]: useDraftStore.getState().draftsByChapter[chapterNumber] ?? [] },
      runningChapters: new Set(),
    })
    const next = row?.draft
    await swapChapterTab(tab.id, next
      ? () => openDraftInChapterView(next, title, session)
      : () => { openChapterPlan(chapterNumber, title, session); return true })
  })

  const reopen = (initialDraftId?: number) => whileSwitching(async () => {
    setAsk(null)
    const session = captureProjectSession(useProjectStore.getState().currentProject)
    if (!session) return
    const unsaved = () => useEditorStore.getState().tabs.find(candidate => candidate.id === tab.id)?.dirty
    if (initialDraftId !== undefined && unsaved()) {
      try {
        await draft.save(draft.currentBodyRef.current, true)
      } catch {
        return
      }
      if (unsaved()) return
    }
    const before = useEditorStore.getState().tabs.find(candidate => candidate.id === tab.id)?.content
    try {
      const result = await reopenFinalizedChapter(session, initialDraftId === undefined ? { chapterNumber } : { chapterNumber, initialDraftId })
      if (!result.success) throw new Error(result.error)
      const reopened = (await fetchChapterDrafts(chapterNumber, session)).find(candidate => candidate.id === result.draftId)
      if (!isProjectSessionCurrent(session) || !reopened) return
      globalEventBus.emit('REFRESH_RESOURCE', { resources: ['drafts'], projectPath: session.projectPath, projectSession: session })
      if (!result.created) toast.info(text('这一章已有一份重开稿，已打开它。', 'This chapter already has a reopened draft. It is open now.'))
      await swapChapterTab(tab.id, () => openDraftInChapterView(reopened, title, session), before)
    } catch (error) {
      if (!isProjectSessionCurrent(session)) return
      const reason = displayedErrorMessage(currentInterfaceLocale(), error)
      toast.error(text(`没能重新打开${chapterLabel(chapterNumber, text)}：${reason}`, `Could not reopen ${chapterLabel(chapterNumber, text).toLowerCase()}: ${reason}`))
    }
  })

  const deleteManuscript = async () => {
    await deleteFinalizedChapter({
      project: useProjectStore.getState().currentProject,
      projectPath: projectKey,
      draftId: meta.id,
      chapterNumber,
      displayName: chapterLabel(chapterNumber, text),
      tabFilePath: filePath,
      surface: 'manuscript',
    })
    if (!useEditorStore.getState().tabs.some(candidate => candidate.id === tab.id)) navigate({ kind: 'chapter', chapterNumber })
  }

  const deleteLabel = reopening ? text('放弃修改…', 'Discard changes…') : text('删除这一稿…', 'Delete this draft…')
  const moreGroups: MenuGroupSpec[] = [
    ...(review && !sheetOpen && !focus ? [{ id: 'chapter', items: [
      { id: 'report', label: text('查看审稿记录', 'View review record'), onSelect: () => setSheet(true) },
    ] }] : []),
    ...(stage === 'superseded' ? [] : [{ id: 'danger', tone: 'danger' as const, items: stage === 'final'
      ? [{ id: 'delete', label: text('删除正文…', 'Delete manuscript…'), disabled: busy, onSelect: () => void deleteManuscript() }]
      : [{ id: 'delete', label: deleteLabel, disabled: busy, onSelect: () => setAsk('delete') }] }]),
  ]
  const more = moreGroups.length > 0
    ? <Menu label={text('更多操作', 'More actions')} icon={<MoreHorizontal size={16} aria-hidden />} groups={moreGroups} />
    : null
  const historyBtn = (
    <Button variant="secondary" onClick={() => navigate({ kind: 'resource', page: 'history' })}>
      <History size={15} aria-hidden />{text('历史版本', 'History')}
    </Button>
  )
  const nextRow = chapters.find(row => row.number > chapterNumber)

  const bar = (() => {
    switch (stage) {
      case 'draft':
      case 'reviewed':
      case 'revised':
        return (
          <>
            <Button variant="primary" disabled={finalizeLocked} onClick={() => draft.requestFinalize(() => setAsk('finalize'))}>
              <BadgeCheck size={15} aria-hidden />{text('定稿', 'Finalize')}
            </Button>
            <Button variant="secondary" disabled={busy || !tab.dirty} onClick={() => void draft.save(draft.currentBodyRef.current)}>
              <Save size={15} aria-hidden />{text('保存', 'Save')}
            </Button>
            {historyBtn}
            {more}
            <span className="stage-ch-hint">{lockHint ?? finalizeHint ?? text(`直接编辑正文，${commandLabel('s')} 随时保存`, `Edit directly; ${commandLabel('s')} saves`)}</span>
          </>
        )
      case 'merge':
        return (
          <>
            <Button variant="primary" disabled={reviseLocked} onClick={() => { setMergeLater(false); if (pending) openRevision(pending) }}>
              {text('打开修稿合并', 'Open revision merge')}
            </Button>
            {historyBtn}
            {more}
            <span className="stage-ch-hint">{lockHint ?? text('有一份待合并修稿，逐段选择后完成合并', 'A revision is ready; choose paragraph by paragraph to merge')}</span>
          </>
        )
      case 'final':
        return (
          <>
            {nextRow && (
              <Button variant="primary" onClick={() => navigate({ kind: 'chapter', chapterNumber: nextRow.number })}>
                {nextRow.phase === 'todo' ? text(`写第 ${nextRow.number} 章`, `Write chapter ${nextRow.number}`) : text(`打开第 ${nextRow.number} 章`, `Open chapter ${nextRow.number}`)}
              </Button>
            )}
            {openReopenDraft ? (
              <Button variant="secondary" onClick={() => navigate({ kind: 'chapter', chapterNumber })}>
                <PencilLine size={15} aria-hidden />{text('打开重开稿', 'Open reopened draft')}
              </Button>
            ) : (
              <Button variant="secondary" disabled={busy} onClick={() => setAsk('reopen')}>
                <PencilLine size={15} aria-hidden />{text('重新打开修改', 'Reopen to edit')}
              </Button>
            )}
            {historyBtn}
            {more}
            <span className="stage-ch-hint">{lockHint ?? text('已定稿，只读', 'Finalized; read-only')}</span>
          </>
        )
      case 'archived':
        return (
          <>
            <Button variant="secondary" onClick={() => navigate({ kind: 'chapter', chapterNumber })}>{text('回到当前稿', 'Back to the current draft')}</Button>
            {historyBtn}
            {more}
            <span className="stage-ch-hint">{text('已归档，只读', 'Archived; read-only')}</span>
          </>
        )
      case 'superseded':
        return (
          <>
            <Button variant="secondary" onClick={() => navigate({ kind: 'chapter', chapterNumber })}>{text('回到当前稿', 'Back to the current draft')}</Button>
            {historyBtn}
            {more}
            <span className="stage-ch-hint">{text('已被替换的定稿，只读', 'Replaced final; read-only')}</span>
          </>
        )
      default:
        return null
    }
  })()

  const unitCount = countDraftUnits(tab.content ?? '')
  const units = unitCount.toLocaleString(locale)

  return (
    <>
      {!draft.mergeData && <div className="stage-ch-actions stage-ch-actions-sticky">{bar}</div>}
      <div className="stage-ch-notices">
        {!draft.mergeData && reopening && (
          <Notice title={text(`正在修改已定稿的${chapterLabel(chapterNumber, text)}`, `Editing finalized ${chapterLabel(chapterNumber, text).toLowerCase()}`)}>
            {text('定稿后替换原定稿；在那之前，后面的章节仍以原定稿为准。通过 Agent MCP 审稿时请注意核对与后续章节的一致性。', 'Finalizing replaces the current final; until then, later chapters still build on it. Check consistency with later chapters when reviewing via Agent MCP.')}
          </Notice>
        )}
        {!draft.mergeData && olderDraft && (
          <Notice
            title={text('这一稿不能直接定稿', 'This draft cannot be finalized directly')}
            actions={<Button variant="secondary" size="sm" disabled={reviseLocked} onClick={() => void reopen(meta.id)}>{text('以这一稿重新打开', 'Reopen with this draft')}</Button>}
          >
            {text(`${chapterLabel(chapterNumber, text)}已有定稿。要用这一稿替换它，以这一稿重新打开本章，改完再定稿。`, `${chapterLabel(chapterNumber, text)} is already finalized. To replace it with this draft, reopen the chapter with this draft, then finalize.`)}
          </Notice>
        )}
        {!draft.mergeData && stale.length > 0 && (
          <Notice
            tone="warn"
            title={text(`有 ${stale.length} 份修稿不能再合并`, `${stale.length} revision(s) can no longer be merged`)}
            actions={(
              <>
                <Button variant="secondary" size="sm" disabled={reviseLocked} onClick={() => openRevision(stale.at(-1)!)}>{text('查看修稿', 'View revision')}</Button>
                <Button variant="danger" size="sm" disabled={busy} onClick={() => setAsk('discard')}>{text('丢弃…', 'Discard…')}</Button>
              </>
            )}
          >
            {staleReasons.has('edited') && text('修稿生成之后正文又改过，合并会覆盖这些修改。', 'The text changed after the revision was generated, so merging would overwrite those edits. ')}
            {staleReasons.has('unsourced') && text('较早的修稿没有记下生成时依据的正文，无法确认合并会不会覆盖之后的修改。', 'An older revision did not record the text it was generated from, so there is no way to tell whether merging would overwrite later edits. ')}
            {text('可以查看修稿手动摘取，或丢弃后重新修稿。', 'View it to copy parts by hand, or discard it and revise again.')}
          </Notice>
        )}
        {draft.finalizationConflict && (
          <Notice tone="warn" title={text('已保留后续编辑', 'Later edits kept')}>
            {text('定稿完成事件没有覆盖这次编辑；请先处理本地后续修改与已定稿版本的差异。', 'Finalization did not overwrite this edit. Resolve the difference between your later local changes and the finalized version first.')}
          </Notice>
        )}
      </div>
      {stage === 'final' && draft.finalizationPublication === 'pending' && (
        <Notice tone="warn" title={text('定稿已保存，正文文件尚未写入', 'Final saved. Manuscript file pending.')}>
          <Button variant="secondary" disabled={busy} onClick={() => void draft.retryManuscriptPublication()}>
            {text('重新写入正文', 'Write again')}
          </Button>
        </Notice>
      )}
      {stage === 'final' && draft.finalizationPublication === 'published' && (
        <p role="status" className="stage-ch-hint">{text('已写入项目目录', 'Written to the project folder')}</p>
      )}
      {draft.mergeData && (
        <MergeView
          data={draft.mergeData}
          versionLabel={versionLabel}
          recheck={opened?.recheckOnMerge === true}
          onComplete={draft.completeMerge}
          onLater={() => { setMergeLater(true); draft.closeMerge() }}
        />
      )}
      {sheetOpen && review && sheetSlot && createPortal(
        <ReviewSheet
          checklist={checklist}
          reportText={review.report}
          subtitle={text(`基于草稿 v${meta.version}`, `Based on draft v${meta.version}`)}
          onClose={() => setSheet(false)}
        />,
        sheetSlot,
      )}
      <InkDialog
        open={ask === 'finalize'}
        onOpenChange={open => { if (!open) setAsk(null) }}
        title={text(`定稿第 ${chapterNumber} 章？`, `Finalize chapter ${chapterNumber}?`)}
        description={reopening
          ? text(`定稿后这一稿替换第 ${chapterNumber} 章现在的定稿，后面的章节都以它为准。`, `Finalizing replaces the current final of chapter ${chapterNumber} with this draft. Later chapters build on it.`)
          : text('定稿是这部作品里的一次提交。提交后本章只读，后面的章节都以它为准。', 'Finalizing commits this chapter to the book. It becomes read-only and later chapters build on it.')}
        footer={(
          <>
            <Button variant="secondary" onClick={() => setAsk(null)}>{text('再看看', 'Not yet')}</Button>
            <Button variant="primary" disabled={!draft.canFinalize || preview.pending} onClick={() => { setAsk(null); void draft.finalize() }}>{text('确认定稿', 'Finalize')}</Button>
          </>
        )}
      >
        <ul className="stage-ch-commit">
          {reopening
            ? <li><b>{text('替换正文。', 'Replaces the manuscript.')}</b>{text(`这 ${units} 字成为第 ${chapterNumber} 章正文，同时保存为正文文件；原定稿留在版本历史里。`, `This ${units}-word text becomes chapter ${chapterNumber} and is saved as the manuscript file. The previous final stays in version history.`)}</li>
            : <li><b>{text('写入正文。', 'Writes the manuscript.')}</b>{text(`这 ${units} 字成为第 ${chapterNumber} 章正文，同时保存为正文文件。`, `This ${units}-word text becomes chapter ${chapterNumber} and is saved as the manuscript file.`)}</li>}
          <li>{text('定稿在本机完成。需要剧情总结或人物更新时，可另行交给 Agent。', 'Finalization runs locally. Ask your agent separately for summaries or character updates.')}</li>
          <li><b>{text('之后不能直接修改。', 'No direct edits afterwards.')}</b>{text('要再改，在本章点「重新打开修改」。', 'To change it again, choose Reopen to edit on this chapter.')}</li>
        </ul>
        {reopening && <ReplacementImpactPreview impact={preview.impact} />}
        {tab.dirty && <Notice tone="info" title={text('还没保存的修改会一并定稿', 'Unsaved edits are included')}>{text('定稿以你现在看到的正文为准。', 'Finalization uses the text exactly as you see it now.')}</Notice>}
      </InkDialog>
      <DangerConfirm
        open={ask === 'discard'}
        onOpenChange={open => { if (!open) setAsk(null) }}
        title={text(`丢弃 ${stale.length} 份不能合并的修稿？`, `Discard ${stale.length} unmergeable revision(s)?`)}
        consequence={text('这些修稿不再出现在这一章里；正文不变。', 'These revisions no longer appear on this chapter. The text is unchanged.')}
        recoverability={text('丢弃后不能再查看或合并。', 'Discarded revisions cannot be viewed or merged again.')}
        confirmLabel={text('丢弃修稿', 'Discard revisions')}
        cancelLabel={text('取消', 'Cancel')}
        onConfirm={() => void draft.discardRevisions(stale.map(revision => revision.id))}
      />
      <DangerConfirm
        open={ask === 'delete'}
        onOpenChange={open => { if (!open) setAsk(null) }}
        title={reopening
          ? text(`放弃对${chapterLabel(chapterNumber, text)}的修改？`, `Discard changes to ${chapterLabel(chapterNumber, text).toLowerCase()}?`)
          : text(`删除${chapterLabel(chapterNumber, text)} v${meta.version}？`, `Delete ${chapterLabel(chapterNumber, text)} v${meta.version}?`)}
        consequence={reopening
          ? text(`这份重开稿和它的审稿、修稿记录都会被删除，${chapterLabel(chapterNumber, text)}回到原定稿。`, `This reopened draft and its review and revision records are deleted. ${chapterLabel(chapterNumber, text)} goes back to its final.`)
          : text('这一稿的正文以及它的审稿、修稿记录都会被删除。', 'This draft’s text and its review and revision records are deleted.')}
        recoverability={reopening
          ? text('放弃后这些修改无法恢复；原定稿不受影响。', 'These changes cannot be recovered. The final is not affected.')
          : text('删除后无法恢复；本章其他版本不受影响。', 'This cannot be undone. Other versions of this chapter are kept.')}
        confirmLabel={reopening ? text('放弃修改', 'Discard changes') : text('删除这一稿', 'Delete this draft')}
        cancelLabel={text('取消', 'Cancel')}
        onConfirm={() => void deleteThisDraft()}
      />
      <InkDialog
        open={ask === 'reopen'}
        onOpenChange={open => { if (!open) setAsk(null) }}
        title={text(`重新打开第 ${chapterNumber} 章？`, `Reopen chapter ${chapterNumber}?`)}
        description={text('现在的定稿会复制成新稿，照常编辑、审稿、修稿。新稿定稿后替换现在的定稿，在那之前仍用现在的定稿。', 'The current final is copied into a new draft to edit, review and revise as usual. Finalizing it replaces the current final; until then, the current final still applies.')}
        footer={(
          <>
            <Button variant="secondary" onClick={() => setAsk(null)}>{text('取消', 'Cancel')}</Button>
            <Button variant="primary" disabled={busy} onClick={() => void reopen()}>{text('重新打开', 'Reopen')}</Button>
          </>
        )}
      >
        <ul className="stage-ch-commit">
          <li><b>{text('后面的章节不会跟着改。', 'Later chapters are not changed.')}</b>{text('已写的后续章、蓝图和角色状态都保留；新稿定稿后会列出可能和它不符的地方。', 'Later chapters, blueprints and character states are kept. After the new draft is finalized, you see what may no longer match it.')}</li>
          <li><b>{text('随时可以放弃。', 'You can discard it.')}</b>{text(`在「更多」里放弃修改，第 ${chapterNumber} 章回到现在的定稿。`, `Choose Discard changes under More to return chapter ${chapterNumber} to its current final.`)}</li>
        </ul>
      </InkDialog>
    </>
  )
}
