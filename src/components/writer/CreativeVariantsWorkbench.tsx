import { useFinalizeTarget } from './quick-finalize'
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react'
import { BadgeCheck, Check, Copy, Save } from 'lucide-react'
import {
  CREATIVE_VARIANT_SLOTS,
  readSlotContents,
  variantKindLabel,
  variantSlotLabel,
  type CreativeVariantFinalization,
  type CreativeVariantKind,
  type CreativeVariantSlot,
} from '../../shared/creative-variants'
import { countDraftUnits } from '../../shared/draft-units'
import { globalEventBus } from '../../shared/event-bus'
import { pluralEn } from '../../shared/plural-en'
import { sqliteTime } from '../../shared/sqlite-time'
import { useLocaleStore } from '../../stores/locale-store'
import { useProjectStore } from '../../stores/project-store'
import { captureProjectSession, isProjectSessionCurrent, isProjectSessionPath } from '../project-session-gate'
import { finalizeCreativeVariant, loadCreativeVariants, notifyVariantStatsChanged, saveCreativeVariant } from '../../services/creative-variants'
import { Button } from '../ui/Button'
import { toast } from '../ui/Toast'

interface CreativeVariantsWorkbenchProps {
  kind: Extract<CreativeVariantKind, 'outline' | 'blueprint'>
  scopeKey: string
  scopeLabel?: string
  projectKey: string
  /** 若 6 个槽位初始全空，则自动用当前已有内容填充槽位 1，避免作者打开已有书看到空白。 */
  initialSeedContent?: string
  placeholder?: string
  rows?: number
  onFinalized?: (content: string, sourceSlot: CreativeVariantSlot | null) => void | Promise<void>
}

const EMPTY_CONTENTS: Record<CreativeVariantSlot, string> = { 1: '', 2: '', 3: '', 4: '', 5: '', 6: '' }

/**
 * 大纲 / 细纲 定稿 + 六稿并行工坊：
 * - 最左侧提供「大纲定稿 / 细纲定稿」按钮，可直接查看、编辑并保存定稿
 * - 右侧提供 1 至 6 六份独立候选版本
 * - 任一版本确定后可一键「设为大纲定稿 / 设为细纲定稿」
 */
export default function CreativeVariantsWorkbench(props: CreativeVariantsWorkbenchProps) {
  const lease = useProjectStore(s => s.currentProject?.sessionLease)
  return <CreativeVariantsWorkbenchInner key={JSON.stringify([lease, props.projectKey, props.kind, props.scopeKey])} {...props} />
}

function CreativeVariantsWorkbenchInner({
  kind,
  scopeKey,
  scopeLabel,
  projectKey,
  initialSeedContent = '',
  placeholder,
  rows = 12,
  onFinalized,
}: CreativeVariantsWorkbenchProps) {
  const text = useLocaleStore(s => s.text)
  const locale = useLocaleStore(s => s.locale)
  const [zhKind, enKind] = variantKindLabel(kind)

  const [activeSlot, setActiveSlot] = useState<CreativeVariantSlot>(1)
  const [contents, setContents] = useState<Record<CreativeVariantSlot, string>>(EMPTY_CONTENTS)
  const [finalization, setFinalization] = useState<CreativeVariantFinalization | null>(null)
  const [finalDraft, setFinalDraft] = useState('')
  const [finalDirty, setFinalDirty] = useState(false)
  const [loading, setLoading] = useState(true)
  const [saving, setSaving] = useState(false)
  const [finalizing, setFinalizing] = useState(false)
  const [dirtySlots, setDirtySlots] = useState<Set<CreativeVariantSlot>>(() => new Set())
  const [viewingFinal, setViewingFinal] = useState(false)

  const editorTextareaRef = useRef<HTMLTextAreaElement>(null)
  const pending = useRef<{ timer: ReturnType<typeof setTimeout>, flush: () => void } | null>(null)
  const writes = useRef(new Map<CreativeVariantSlot, { value: string, done: Promise<boolean> }>())
  const contentsRef = useRef(contents)
  const finalDraftRef = useRef(finalDraft)
  const dirtySlotsRef = useRef(dirtySlots)
  const finalDirtyRef = useRef(finalDirty)
  const seedRef = useRef(initialSeedContent)
  const seededRef = useRef(false)
  useLayoutEffect(() => {
    contentsRef.current = contents
    finalDraftRef.current = finalDraft
    dirtySlotsRef.current = dirtySlots
    finalDirtyRef.current = finalDirty
    seedRef.current = initialSeedContent
  }, [contents, finalDraft, dirtySlots, finalDirty, initialSeedContent])

  // 卸载时仍要用编辑开始时的会话，不能把延迟保存交给同路径的新连接。
  const [owner] = useState(() => captureProjectSession(useProjectStore.getState().currentProject))
  const getSession = useCallback(() => (
    isProjectSessionCurrent(owner) && isProjectSessionPath(owner, projectKey) ? owner : null
  ), [owner, projectKey])

  useEffect(() => {
    let active = true
    const session = getSession()
    if (!session) {
      queueMicrotask(() => {
        if (active) setLoading(false)
      })
      return () => { active = false }
    }
    void loadCreativeVariants(session, kind, scopeKey).then(async group => {
      if (!active || !isProjectSessionCurrent(session)) return
      const next = readSlotContents(group)
      const allEmpty = CREATIVE_VARIANT_SLOTS.every(slot => !next[slot].trim())
      const seed = seedRef.current.trim()
      if (!allEmpty) {
        seededRef.current = true
      } else if (seed) {
        seededRef.current = true
        next[1] = seedRef.current
        try {
          await saveCreativeVariant(session, { kind, scopeKey, slot: 1, title: `${zhKind}1`, content: seedRef.current })
        } catch {
          // Non-fatal: still keep in local editor state
        }
      }
      if (!active || !isProjectSessionCurrent(session)) return
      setContents(next)
      setActiveSlot(CREATIVE_VARIANT_SLOTS.find(slot => next[slot].trim()) ?? 1)
      setFinalization(group.finalization)
      setFinalDraft(group.finalization?.content ?? '')
      setFinalDirty(false)
      setLoading(false)
    }).catch(() => {
      if (!active) return
      setContents({ ...EMPTY_CONTENTS })
      setFinalization(null)
      setFinalDraft('')
      setFinalDirty(false)
      setLoading(false)
    })
    return () => {
      active = false
      pending.current?.flush()
    }
  }, [kind, scopeKey, projectKey, getSession, zhKind])

  // 若父组件的异步种子（如大纲 synopsis）晚于槽位加载到达，且当前 6 槽全空未编辑，则补填槽位 1
  useEffect(() => {
    if (loading || seededRef.current) return
    const seed = initialSeedContent.trim()
    if (!seed) return
    if (dirtySlotsRef.current.size > 0 || finalDirtyRef.current) return
    const allEmpty = CREATIVE_VARIANT_SLOTS.every(slot => !contentsRef.current[slot].trim())
    if (!allEmpty) {
      seededRef.current = true
      return
    }
    const session = getSession()
    if (!session) return
    seededRef.current = true
    let active = true
    void saveCreativeVariant(session, { kind, scopeKey, slot: 1, title: `${zhKind}1`, content: initialSeedContent })
      .catch(() => {})
      .finally(() => {
        if (!active || !isProjectSessionCurrent(session)) return
        if (dirtySlotsRef.current.size > 0 || !CREATIVE_VARIANT_SLOTS.every(slot => !contentsRef.current[slot].trim())) return
        setContents(prev => ({ ...prev, 1: initialSeedContent }))
        setActiveSlot(1)
      })
    return () => { active = false }
  }, [loading, initialSeedContent, getSession, kind, scopeKey, zhKind])

  // 外部 Agent 通过 MCP 写入大纲/细纲 1-6 时自动刷新未编辑中的槽位
  useEffect(() => {
    const sync = (projectSession: Parameters<typeof isProjectSessionCurrent>[0]) => {
      if (!isProjectSessionCurrent(projectSession) || !isProjectSessionPath(projectSession, projectKey)) return
      void loadCreativeVariants(projectSession, kind, scopeKey).then(group => {
        if (!isProjectSessionCurrent(projectSession)) return
        setContents(prev => {
          const next = { ...prev }
          for (const slot of CREATIVE_VARIANT_SLOTS) {
            if (!dirtySlotsRef.current.has(slot)) {
              next[slot] = group.slots[slot]?.content ?? ''
            }
          }
          return next
        })
        setFinalization(group.finalization)
        if (!finalDirtyRef.current) {
          setFinalDraft(group.finalization?.content ?? '')
        }
      }).catch(() => {})
    }
    const offRefresh = globalEventBus.on('REFRESH_RESOURCE', ({ projectSession, resources }) => {
      const matched = kind === 'blueprint'
        ? resources.some(r => r === 'blueprints' || r === 'all')
        : resources.includes('all')
      if (matched) sync(projectSession)
    })
    const offArch = kind === 'outline'
      ? globalEventBus.on('ARCH_FILE_UPDATED', ({ projectSession, fileName }) => {
          if (fileName === 'synopsis.md') sync(projectSession)
        })
      : () => {}
    return () => { offRefresh(); offArch() }
  }, [kind, scopeKey, projectKey])

  const persistSlot = (slot: CreativeVariantSlot, value: string, silent = false): Promise<boolean> => {
    if (pending.current) {
      clearTimeout(pending.current.timer)
      pending.current = null
    }
    const session = getSession()
    if (!session) return Promise.resolve(false)
    // 失焦、切槽和定稿可能同时触发。同值复用写入，不同值依次保存。
    const previous = writes.current.get(slot)
    if (previous?.value === value) return previous.done
    setSaving(true)
    const save = async () => {
      if (previous) await previous.done
      if (!isProjectSessionCurrent(session)) return false
      try {
        await saveCreativeVariant(session, { kind, scopeKey, slot, title: `${zhKind}${slot}`, content: value })
        if (!isProjectSessionCurrent(session)) return false
        if (contentsRef.current[slot] === value) {
          setDirtySlots(prev => {
            const next = new Set(prev)
            next.delete(slot)
            return next
          })
          if (!silent) toast.success(text(`已保存${zhKind}${slot}`, `Saved ${enKind} ${slot}`))
        }
        return true
      } catch {
        toast.error(text(`保存${zhKind}${slot}失败`, `Could not save ${enKind} ${slot}`))
        return false
      }
    }
    const done = save().finally(() => {
      if (writes.current.get(slot)?.done === done) writes.current.delete(slot)
      setSaving(writes.current.size > 0)
    })
    writes.current.set(slot, { value, done })
    return done
  }

  const handleEdit = (value: string) => {
    if (viewingFinal) {
      setFinalDraft(value)
      setFinalDirty(true)
      return
    }
    const slot = activeSlot
    setContents(prev => ({ ...prev, [slot]: value }))
    setDirtySlots(prev => new Set(prev).add(slot))
    if (pending.current) clearTimeout(pending.current.timer)
    const flush = () => { void persistSlot(slot, value, true) }
    pending.current = { timer: setTimeout(flush, 700), flush }
  }

  const handleSelectFinal = () => {
    if (viewingFinal) return
    if (dirtySlots.has(activeSlot)) {
      void persistSlot(activeSlot, contentsRef.current[activeSlot], true)
    }
    setViewingFinal(true)
  }

  const handleSelectSlot = (nextSlot: CreativeVariantSlot) => {
    if (!viewingFinal && nextSlot === activeSlot) return
    if (!viewingFinal && dirtySlots.has(activeSlot)) {
      void persistSlot(activeSlot, contentsRef.current[activeSlot], true)
    }
    setActiveSlot(nextSlot)
    setViewingFinal(false)
  }

  const handleFinalize = async (requested?: CreativeVariantSlot) => {
    const fromFinal = requested === undefined && viewingFinal
    const chosen = requested ?? activeSlot
    if (finalizing || loading || (requested && finalDirty)) return
    const session = getSession()
    if (!session) return
    const targetText = fromFinal ? finalDraftRef.current : contentsRef.current[chosen]
    const sourceSlot = fromFinal ? (finalization?.sourceSlot ?? null) : chosen
    if (!targetText.trim()) {
      toast.info(fromFinal
        ? text(`当前${zhKind}定稿为空，请先写入内容或从 ${zhKind}1–6 载入后再定稿`, `Final ${enKind} is empty; write content or load from ${enKind} 1–6 first`)
        : text(`当前${zhKind}${chosen}为空，请先写入内容后再定稿`, `${enKind} ${chosen} is empty; write content before finalizing`))
      return
    }
    setFinalizing(true)
    try {
      if (!fromFinal && dirtySlots.has(chosen)) {
        if (!await persistSlot(chosen, targetText, true)) return
      }
      if (!isProjectSessionCurrent(session)) return
      const result = await finalizeCreativeVariant(session, {
        kind,
        scopeKey,
        sourceSlot,
        title: sourceSlot ? `${zhKind}定稿（来自${zhKind}${sourceSlot}）` : `${zhKind}定稿`,
        content: targetText,
      })
      if (!isProjectSessionCurrent(session)) return
      if (requested) {
        setActiveSlot(requested)
        setViewingFinal(false)
      }
      setFinalization(result)
      setFinalDraft(result.content)
      setFinalDirty(false)
      await onFinalized?.(targetText, sourceSlot)
      notifyVariantStatsChanged()
      toast.success(fromFinal
        ? text(`已保存${zhKind}定稿`, `Saved Final ${enKind}`)
        : text(`已完成${zhKind}定稿（采用${zhKind}${chosen}）`, `${enKind} finalized from ${enKind} ${chosen}`))
    } catch {
      toast.error(text(`${zhKind}定稿失败，请稍后重试`, `Could not finalize ${enKind}`))
    } finally {
      setFinalizing(false)
    }
  }

  useFinalizeTarget({
    kind, scopeKey,
    enabled: loading || finalizing || saving || finalDirty ? [] : CREATIVE_VARIANT_SLOTS.filter(i => contents[i].trim()),
    run: handleFinalize,
  })

  const currentText = viewingFinal ? finalDraft : contents[activeSlot]
  const currentCount = countDraftUnits(currentText)
  const finalCount = countDraftUnits(finalDraft)
  const currentDirty = viewingFinal ? finalDirty : dirtySlots.has(activeSlot)
  const filledSlots = CREATIVE_VARIANT_SLOTS.filter(slot => contents[slot].trim().length > 0)
  const defaultPlaceholder = viewingFinal
    ? text(`在此编写或修改${zhKind}定稿；也可从 ${zhKind}1–6 载入内容，完成后点右上角「保存${zhKind}定稿」…`, `Write or refine the Final ${enKind} here, or load from ${enKind} 1–6, then click Save Final…`)
    : kind === 'outline'
      ? text(`在此编写${zhKind}${activeSlot}（可存放不同走向、结构或卖点方案，确定后一键设为定稿）…`, `Write ${enKind} ${activeSlot} here to explore ideas, then set as final…`)
      : text(`在此编写${zhKind}${activeSlot}（可存放不同节奏、冲突或场景编排方案，确定后一键设为定稿）…`, `Write ${enKind} ${activeSlot} here to explore beats, then set as final…`)

  return (
    <section className="wa-variants-panel" data-kind={kind} aria-label={text(`${zhKind}定稿与六稿并行`, `Final ${enKind} and 1–6 variants`)}>
      <div className="wa-variants-head">
        <div className="wa-variants-title-group">
          <h2 className="wa-variants-title">
            {text(`${zhKind}定稿与 1–6 候选`, `Final ${enKind} & 1–6`)}
            {scopeLabel && <span className="wa-variants-scope"> · {scopeLabel}</span>}
          </h2>
          {finalization && (
            <span className="wa-variants-final-badge">
              <BadgeCheck size={13} aria-hidden />
              {finalization.sourceSlot
                ? text(`已定稿（${zhKind}${finalization.sourceSlot} · ${sqliteTime(finalization.finalizedAt).toLocaleString(locale, { month: 'numeric', day: 'numeric', hour: '2-digit', minute: '2-digit' })}）`, `Finalized (${enKind} ${finalization.sourceSlot})`)
                : text(`已定稿（${sqliteTime(finalization.finalizedAt).toLocaleString(locale, { month: 'numeric', day: 'numeric', hour: '2-digit', minute: '2-digit' })}）`, 'Finalized')}
            </span>
          )}
        </div>

        <div className="wa-variants-toolbar">
          {!viewingFinal && (
            <Button
              variant="secondary"
              size="sm"
              disabled={saving || loading}
              onClick={() => void persistSlot(activeSlot, contents[activeSlot], false)}
            >
              <Save size={13} aria-hidden />
              {saving ? text('保存中…', 'Saving…') : dirtySlots.has(activeSlot) ? text('保存当前', 'Save') : text('已保存', 'Saved')}
            </Button>
          )}
          <Button
            variant="primary"
            size="sm"
            disabled={finalizing || loading || !currentText.trim()}
            onClick={() => void handleFinalize()}
          >
            <BadgeCheck size={14} aria-hidden />
            {finalizing
              ? text('定稿中…', 'Finalizing…')
              : viewingFinal
                ? text(`保存${zhKind}定稿`, `Save final ${enKind}`)
                : text(`设为${zhKind}定稿`, `Set as final ${enKind}`)}
          </Button>
        </div>
      </div>

      <div className="wa-variants-tabs" role="tablist" aria-label={text(`${zhKind}定稿与候选槽位`, `Final ${enKind} and slots`)}>
        <button
          type="button"
          role="tab"
          aria-selected={viewingFinal}
          className="wa-variant-tab wa-variant-tab--final"
          data-filled={finalCount > 0 || undefined}
          data-final={Boolean(finalization) || undefined}
          onClick={handleSelectFinal}
        >
          <BadgeCheck size={13} className="wa-variant-tab-check" aria-hidden />
          <span className="wa-variant-tab-name">{text(`${zhKind}定稿`, `Final ${enKind}`)}</span>
          <span className="wa-variant-tab-meta">
            {finalCount > 0 ? text(`${finalCount.toLocaleString(locale)} 字`, `${finalCount.toLocaleString(locale)}w`) : text('未定稿', 'None')}
          </span>
        </button>

        {CREATIVE_VARIANT_SLOTS.map(slot => {
          const words = countDraftUnits(contents[slot])
          const isFinalSource = finalization?.sourceSlot === slot
          const isActive = !viewingFinal && activeSlot === slot
          return (
            <button
              key={slot}
              type="button"
              role="tab"
              aria-selected={isActive}
              className="wa-variant-tab"
              data-filled={words > 0 || undefined}
              data-final={isFinalSource || undefined}
              onClick={() => handleSelectSlot(slot)}
            >
              <span className="wa-variant-tab-name">{variantSlotLabel(kind, slot, text)}</span>
              <span className="wa-variant-tab-meta">
                {words > 0 ? text(`${words.toLocaleString(locale)} 字`, `${words.toLocaleString(locale)}w`) : text('空', 'Empty')}
              </span>
              {isFinalSource && <Check size={12} className="wa-variant-tab-check" aria-hidden />}
            </button>
          )
        })}
      </div>

      <div className="wa-variants-grid">
        <div className="wa-variants-pane">
          <div className="wa-variants-pane-bar">
            <span>
              <strong>{viewingFinal ? text(`${zhKind}定稿`, `Final ${enKind}`) : variantSlotLabel(kind, activeSlot, text)}</strong>
              {' · '}
              {text(`${currentCount.toLocaleString(locale)} 字`, `${currentCount.toLocaleString(locale)} ${pluralEn(currentCount, 'word')}`)}
              {currentDirty && <em className="wa-variants-dirty"> · {text('编辑中', 'Editing')}</em>}
            </span>
            {viewingFinal && filledSlots.length > 0 ? (
              <div className="wa-variants-pane-actions">
                {filledSlots.map(slot => (
                  <button
                    key={slot}
                    type="button"
                    className="wa-mini-btn"
                    onClick={() => {
                      setFinalDraft(contents[slot])
                      setFinalDirty(true)
                      toast.success(text(`已从${zhKind}${slot}载入，点右上角「保存${zhKind}定稿」生效`, `Loaded from ${enKind} ${slot}; click Save Final to apply`))
                    }}
                  >
                    <Copy size={11} aria-hidden /> {text(`载入${zhKind}${slot}`, `Load #${slot}`)}
                  </button>
                ))}
              </div>
            ) : (
              <span className="wa-card-meta">
                {viewingFinal
                  ? text(`修改后点右上角「保存${zhKind}定稿」生效`, `Click Save Final to commit changes`)
                  : text(`可随时切换 ${zhKind}1–6，确定后点右上角「设为${zhKind}定稿」`, `Switch ${enKind} 1–6 anytime, then click Set as Final`)}
              </span>
            )}
          </div>
          <textarea
            ref={editorTextareaRef}
            className="wa-variants-textarea"
            rows={rows}
            disabled={loading || finalizing}
            value={currentText}
            placeholder={loading ? text('正在读取…', 'Loading…') : (placeholder ?? defaultPlaceholder)}
            onChange={e => handleEdit(e.target.value)}
            onBlur={() => {
              if (!viewingFinal && dirtySlots.has(activeSlot)) {
                void persistSlot(activeSlot, contentsRef.current[activeSlot], true)
              }
            }}
          />
        </div>
      </div>
    </section>
  )
}
