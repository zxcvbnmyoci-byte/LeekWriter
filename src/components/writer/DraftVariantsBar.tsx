import { useFinalizeTarget } from './quick-finalize'
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type MutableRefObject } from 'react'
import { ArrowLeft, ArrowRight, BadgeCheck, Check, Columns2, Copy, Save, X } from 'lucide-react'
import {
  CREATIVE_VARIANT_SLOTS,
  readSlotContents,
  variantSlotLabel,
  type CreativeVariantFinalization,
  type CreativeVariantSlot,
} from '../../shared/creative-variants'
import { countDraftUnits } from '../../shared/draft-units'
import { globalEventBus } from '../../shared/event-bus'
import { useLocaleStore } from '../../stores/locale-store'
import { useProjectStore } from '../../stores/project-store'
import { useWriterAssistantStore } from '../../stores/writer-assistant-store'
import { captureProjectSession, isProjectSessionCurrent, isProjectSessionPath } from '../project-session-gate'
import { loadCreativeVariants, notifyVariantStatsChanged, saveCreativeVariant } from '../../services/creative-variants'
import { toast } from '../ui/Toast'

interface DraftVariantsBarProps {
  draftId?: number
  chapterNumber: number
  projectKey: string
  editable: boolean
  currentContent: string
  currentBodyRef: MutableRefObject<string>
  onApplySlotContent: (nextContent: string) => Promise<void>
  onQuickFinalize?: (content: string) => Promise<void>
  onCompareChange?: (comparing: boolean) => void
  onActiveTabChange?: (tab: 'final' | CreativeVariantSlot) => void
}

type DraftBarTab = 'final' | CreativeVariantSlot

const EMPTY_SLOTS: Record<CreativeVariantSlot, string> = { 1: '', 2: '', 3: '', 4: '', 5: '', 6: '' }
const ALL_COMPARE_OPTIONS: readonly DraftBarTab[] = [...CREATIVE_VARIANT_SLOTS, 'final']

/**
 * 正文页单行「正文定稿 + 草稿 1–6 + 对比精选 + 存为草稿」切换条，
 * 以及全宽双栏「对比精选」工作区（点击对比精选后自动收起右侧栏，左右任意选择草稿 1–6 或定稿双栏对照与互摘）。
 */
export default function DraftVariantsBar(props: DraftVariantsBarProps) {
  return <DraftVariantsBarInner key={`${props.projectKey}:chapter:${props.chapterNumber}:${props.draftId ?? 0}`} {...props} />
}

function DraftVariantsBarInner({
  draftId,
  chapterNumber,
  projectKey,
  editable,
  currentContent,
  currentBodyRef,
  onApplySlotContent,
  onQuickFinalize,
  onCompareChange,
  onActiveTabChange,
}: DraftVariantsBarProps) {
  const text = useLocaleStore(s => s.text)
  const locale = useLocaleStore(s => s.locale)
  const scopeKey = `chapter:${chapterNumber}`

  const [activeTab, setActiveTab] = useState<DraftBarTab>(1)
  const [slots, setSlots] = useState<Record<CreativeVariantSlot, string>>(EMPTY_SLOTS)
  const [finalization, setFinalization] = useState<CreativeVariantFinalization | null>(null)
  const [finalBuffer, setFinalBuffer] = useState('')
  const [mainProse, setMainProse] = useState(false)
  const [ready, setReady] = useState(false)
  const [busy, setBusy] = useState(false)
  const [compareOpen, setCompareOpen] = useState(false)
  const [leftSource, setLeftSource] = useState<DraftBarTab>(1)
  const [rightSource, setRightSource] = useState<DraftBarTab>(2)

  const leftTextareaRef = useRef<HTMLTextAreaElement>(null)
  const rightTextareaRef = useRef<HTMLTextAreaElement>(null)
  const drawerBeforeCompareRef = useRef<boolean | null>(null)
  const syncTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null)
  const compareSaveTimerRef = useRef<Record<number, ReturnType<typeof setTimeout> | undefined>>({})
  const compareFinalTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null)
  const compareFinalDirtyRef = useRef(false)
  const onApplySlotContentRef = useRef(onApplySlotContent)
  const editableRef = useRef(editable)
  const activeTabRef = useRef(activeTab)
  const slotsRef = useRef(slots)
  const finalBufferRef = useRef(finalBuffer)
  const initialBodyRef = useRef(currentContent)
  const compareOpenRef = useRef(compareOpen)
  useLayoutEffect(() => {
    onApplySlotContentRef.current = onApplySlotContent
    editableRef.current = editable
    activeTabRef.current = activeTab
    slotsRef.current = slots
    finalBufferRef.current = finalBuffer
    initialBodyRef.current = currentContent
    compareOpenRef.current = compareOpen
  }, [onApplySlotContent, editable, activeTab, slots, finalBuffer, currentContent, compareOpen])

  const getSession = useCallback(() => {
    const session = captureProjectSession(useProjectStore.getState().currentProject)
    return session && isProjectSessionPath(session, projectKey) ? session : null
  }, [projectKey])

  useEffect(() => {
    onActiveTabChange?.(activeTab)
  }, [activeTab, onActiveTabChange])

  // 组件卸载时重置父级对比态，并立即刷写尚未落库的对比编辑内容（含正文栏与 1–6 槽位）
  useEffect(() => () => {
    onCompareChange?.(false)
    const session = getSession()
    for (const [slotKey, timer] of Object.entries(compareSaveTimerRef.current)) {
      if (timer) {
        clearTimeout(timer)
        compareSaveTimerRef.current[Number(slotKey)] = undefined
        if (session && editableRef.current) {
          const slot = Number(slotKey) as CreativeVariantSlot
          void saveCreativeVariant(session, {
            kind: 'draft',
            scopeKey,
            slot,
            title: `草稿${slot}`,
            content: slotsRef.current[slot],
          }).then(() => notifyVariantStatsChanged()).catch(() => {})
        }
      }
    }
    if (compareFinalTimerRef.current) {
      clearTimeout(compareFinalTimerRef.current)
      compareFinalTimerRef.current = null
    }
    if (compareFinalDirtyRef.current && editableRef.current && activeTabRef.current === 'final' && session) {
      compareFinalDirtyRef.current = false
      const latestFinal = finalBufferRef.current
      if (latestFinal !== currentBodyRef.current) {
        void onApplySlotContentRef.current(latestFinal).catch(() => {})
      }
    }
  }, [onCompareChange, getSession, scopeKey, currentBodyRef])

  // 加载本章草稿 1-6 与正文定稿
  useEffect(() => {
    let alive = true
    const session = getSession()
    if (!session) return () => { alive = false }

    void loadCreativeVariants(session, 'draft', scopeKey).then(async group => {
      if (!alive || !isProjectSessionCurrent(session)) return
      const next = readSlotContents(group)
      const allEmpty = CREATIVE_VARIANT_SLOTS.every(slot => !next[slot].trim())
      const seed = initialBodyRef.current
      const manuscript = group.mainDraftId != null && (draftId == null || group.mainDraftId === draftId)
      setMainProse(manuscript)
      if (manuscript) {
        setSlots(next)
        setActiveTab('final')
        setFinalBuffer(seed)
        setFinalization(group.finalization)
        setReady(true)
        return
      }
      if (allEmpty && seed.trim()) {
        next[1] = seed
        try {
          await saveCreativeVariant(session, { kind: 'draft', scopeKey, slot: 1, title: '草稿1', content: seed })
          notifyVariantStatsChanged()
        } catch {
          // keep local seed
        }
      }
      if (!alive || !isProjectSessionCurrent(session)) return
      // On reopen the editor contains the last selected draft, not always #1.
      // An unmatched body must never be written over an occupied slot.
      if (editable) {
        const selected = CREATIVE_VARIANT_SLOTS.find(i => next[i] === seed)
          ?? CREATIVE_VARIANT_SLOTS.find(i => !next[i].trim())
        setActiveTab(selected ?? 'final')
        if (!selected) setFinalBuffer(seed)
      }
      setSlots(next)
      setFinalization(group.finalization)
      if (!editable || allEmpty || CREATIVE_VARIANT_SLOTS.some(i => next[i] === seed || !next[i].trim())) {
        setFinalBuffer(!editable ? seed : (group.finalization?.content ?? ''))
      }
      if (!editable && (group.finalization || seed.trim())) {
        setActiveTab('final')
      }
      setReady(true)
    }).catch(() => {
      if (!alive) return
      // A failed read must never turn existing prose into a numbered draft.
      setReady(false)
      setActiveTab('final')
      setFinalBuffer(initialBodyRef.current)
    })

    return () => {
      alive = false
      if (syncTimerRef.current) clearTimeout(syncTimerRef.current)
    }
  }, [projectKey, scopeKey, getSession, editable, draftId])

  // 外部 Agent 通过 MCP 写入草稿 1-6 时自动刷新非当前激活槽位与定稿状态
  useEffect(() => globalEventBus.on('REFRESH_RESOURCE', ({ projectSession, resources }) => {
    if (!isProjectSessionCurrent(projectSession) || !isProjectSessionPath(projectSession, projectKey)) return
    if (!resources.some(r => r === 'drafts' || r === 'all')) return
    void loadCreativeVariants(projectSession, 'draft', scopeKey).then(group => {
      if (!isProjectSessionCurrent(projectSession)) return
      setSlots(prev => {
        const next = { ...prev }
        for (const slot of CREATIVE_VARIANT_SLOTS) {
          if (activeTabRef.current !== slot) {
            next[slot] = group.slots[slot]?.content ?? ''
          }
        }
        return next
      })
      setFinalization(group.finalization)
      if (activeTabRef.current !== 'final' && group.finalization) {
        setFinalBuffer(group.finalization.content)
      }
      notifyVariantStatsChanged()
    }).catch(() => {})
  }), [projectKey, scopeKey])

  // 非对比模式下，编辑器正文变化时防抖写回当前激活槽位
  useEffect(() => {
    if (!ready || !editable || compareOpen || busy) return
    const tab = activeTabRef.current
    if (tab === 'final') {
      if (finalBufferRef.current === currentContent) return
      if (syncTimerRef.current) clearTimeout(syncTimerRef.current)
      syncTimerRef.current = setTimeout(() => {
        setFinalBuffer(currentBodyRef.current)
      }, 300)
      return () => {
        if (syncTimerRef.current) clearTimeout(syncTimerRef.current)
      }
    }
    if (slotsRef.current[tab] === currentContent) return
    if (syncTimerRef.current) clearTimeout(syncTimerRef.current)
    syncTimerRef.current = setTimeout(() => {
      const session = getSession()
      if (!session) return
      const latestBody = currentBodyRef.current
      setSlots(prev => prev[tab] === latestBody ? prev : { ...prev, [tab]: latestBody })
      void saveCreativeVariant(session, {
        kind: 'draft',
        scopeKey,
        slot: tab,
        title: `草稿${tab}`,
        content: latestBody,
      }).then(() => notifyVariantStatsChanged()).catch(() => {})
    }, 900)
    return () => {
      if (syncTimerRef.current) clearTimeout(syncTimerRef.current)
    }
  }, [currentContent, editable, ready, compareOpen, busy, scopeKey, getSession, currentBodyRef])

  const tabLabel = (tab: DraftBarTab) => (
    tab === 'final' ? (mainProse && editable ? text('正文', 'Manuscript') : text('正文定稿', 'Final prose')) : variantSlotLabel('draft', tab, text)
  )

  const readTabContent = (tab: DraftBarTab): string => {
    if (tab === 'final') {
      return !compareOpen && activeTab === 'final' ? currentContent : (finalBuffer || finalization?.content || '')
    }
    return !compareOpen && activeTab === tab ? currentContent : slots[tab]
  }

  const persistSlotNow = async (slot: CreativeVariantSlot, body: string, silent = false) => {
    const session = getSession()
    if (!session) return
    setBusy(true)
    try {
      await saveCreativeVariant(session, { kind: 'draft', scopeKey, slot, title: `草稿${slot}`, content: body })
      setSlots(prev => ({ ...prev, [slot]: body }))
      notifyVariantStatsChanged()
      if (!silent) toast.success(text(`已保存草稿${slot}`, `Saved Draft ${slot}`))
    } catch {
      if (!silent) toast.error(text(`保存草稿${slot}失败`, `Could not save Draft ${slot}`))
    } finally {
      setBusy(false)
    }
  }

  const saveCurrentSlotNow = async (silent = false) => {
    const tab = activeTabRef.current
    if (tab === 'final') return
    const body = compareOpenRef.current ? slotsRef.current[tab] : currentBodyRef.current
    await persistSlotNow(tab, body, silent)
  }

  const openCompareMode = async (preferredRight?: DraftBarTab) => {
    if (syncTimerRef.current) {
      clearTimeout(syncTimerRef.current)
      syncTimerRef.current = null
    }
    // 先把当前编辑器里的正文同步到对应槽位，确保双栏拿到最新内容
    const curTab = activeTabRef.current
    const latestBody = currentBodyRef.current
    if (curTab === 'final') {
      setFinalBuffer(latestBody)
    } else if (editable) {
      setSlots(prev => ({ ...prev, [curTab]: latestBody }))
      const session = getSession()
      if (session) {
        await saveCreativeVariant(session, { kind: 'draft', scopeKey, slot: curTab, title: `草稿${curTab}`, content: latestBody }).catch(() => {})
        notifyVariantStatsChanged()
      }
    }

    const nextLeft: DraftBarTab = curTab
    const nextRight: DraftBarTab = preferredRight && preferredRight !== nextLeft
      ? preferredRight
      : (CREATIVE_VARIANT_SLOTS.find(s => s !== nextLeft && slotsRef.current[s].trim().length > 0)
        ?? CREATIVE_VARIANT_SLOTS.find(s => s !== nextLeft)
        ?? 2)
    setLeftSource(nextLeft)
    setRightSource(nextRight)

    // 按下「对比精选」后自动关闭右侧边栏，让两篇草稿最大幅度展示
    const assistant = useWriterAssistantStore.getState()
    drawerBeforeCompareRef.current = assistant.drawerOpen
    if (assistant.drawerOpen) {
      assistant.setDrawerOpen(false)
    }
    setCompareOpen(true)
    onCompareChange?.(true)
  }

  const closeCompareMode = async () => {
    for (const [slotKey, timer] of Object.entries(compareSaveTimerRef.current)) {
      if (timer) {
        clearTimeout(timer)
        compareSaveTimerRef.current[Number(slotKey)] = undefined
      }
    }
    if (compareFinalTimerRef.current) {
      clearTimeout(compareFinalTimerRef.current)
      compareFinalTimerRef.current = null
    }
    const session = getSession()
    if (session && editable) {
      for (const side of [leftSource, rightSource]) {
        if (side !== 'final') {
          await saveCreativeVariant(session, {
            kind: 'draft',
            scopeKey,
            slot: side,
            title: `草稿${side}`,
            content: slotsRef.current[side],
          }).catch(() => {})
        }
      }
      notifyVariantStatsChanged()
    }
    const editedFinal = compareFinalDirtyRef.current
    compareFinalDirtyRef.current = false
    const curTab = editedFinal && editable ? 'final' : activeTabRef.current
    const syncedBody = curTab === 'final' ? finalBufferRef.current : slotsRef.current[curTab]
    if (editable && syncedBody !== currentBodyRef.current) {
      await onApplySlotContent(syncedBody)
      if (editedFinal && activeTabRef.current !== 'final') {
        setActiveTab('final')
      }
    }
    setCompareOpen(false)
    onCompareChange?.(false)
    if (drawerBeforeCompareRef.current) {
      useWriterAssistantStore.getState().setDrawerOpen(true)
    }
    drawerBeforeCompareRef.current = null
  }

  const handleToggleCompare = () => {
    if (compareOpen) {
      void closeCompareMode()
    } else {
      void openCompareMode()
    }
  }

  const handleSwitchTab = async (nextTab: DraftBarTab, adopting = false) => {
    if (!ready) return
    // The main manuscript stays in the editor. Browse and edit alternatives side by side.
    if (mainProse && !adopting) {
      if (nextTab === 'final') {
        if (compareOpen) await closeCompareMode()
      } else if (compareOpen) {
        setLeftSource('final')
        setRightSource(nextTab)
      } else await openCompareMode(nextTab)
      return
    }
    if (compareOpen) {
      // 在对比模式下点击上方槽位按钮：直接切换左侧对照槽位
      if (nextTab === rightSource) {
        setRightSource(leftSource)
      }
      setLeftSource(nextTab)
      setActiveTab(nextTab)
      return
    }
    if (nextTab === activeTab || busy) return
    if (!editable) {
      if (nextTab === 'final') {
        setActiveTab('final')
        return
      }
      await openCompareMode(nextTab)
      toast.info(text(`本章已定稿只读，已进入全宽双栏对比（草稿${nextTab}）`, `Chapter is finalized; opened side-by-side compare with Draft ${nextTab}`))
      return
    }
    const session = getSession()
    if (!session) return
    if (syncTimerRef.current) {
      clearTimeout(syncTimerRef.current)
      syncTimerRef.current = null
    }
    setBusy(true)
    try {
      const prevTab = activeTab
      const prevBody = currentBodyRef.current
      if (prevTab === 'final') {
        setFinalBuffer(prevBody)
      } else {
        await saveCreativeVariant(session, { kind: 'draft', scopeKey, slot: prevTab, title: `草稿${prevTab}`, content: prevBody })
        setSlots(prev => ({ ...prev, [prevTab]: prevBody }))
        notifyVariantStatsChanged()
      }
      const nextContent = nextTab === 'final' ? finalBufferRef.current : (slotsRef.current[nextTab] ?? '')
      if (!isProjectSessionCurrent(session) || prevBody !== currentBodyRef.current) return
      await onApplySlotContent(nextContent)
      if (!isProjectSessionCurrent(session) || currentBodyRef.current !== nextContent) return
      setActiveTab(nextTab)
      return true
    } catch {
      // If the editor accepted the change but saving failed, do not sync it to the previous slot.
      if (currentBodyRef.current === (nextTab === 'final' ? finalBufferRef.current : slotsRef.current[nextTab])) setActiveTab(nextTab)
      toast.error(nextTab === 'final'
        ? text('切换到正文定稿失败', 'Could not switch to Final prose')
        : text(`切换到草稿${nextTab}失败`, `Could not switch to Draft ${nextTab}`))
    } finally {
      setBusy(false)
    }
  }

  const handleCompareEdit = (sideTab: DraftBarTab, value: string) => {
    if (!editable) return
    if (sideTab === 'final') {
      setFinalBuffer(value)
      finalBufferRef.current = value
      compareFinalDirtyRef.current = true
      if (compareFinalTimerRef.current) clearTimeout(compareFinalTimerRef.current)
      compareFinalTimerRef.current = setTimeout(() => {
        compareFinalTimerRef.current = null
        if (!editableRef.current || !compareOpenRef.current || activeTabRef.current !== 'final' || !getSession()) return
        compareFinalDirtyRef.current = false
        const latestFinal = finalBufferRef.current
        if (latestFinal !== currentBodyRef.current) {
          void onApplySlotContentRef.current(latestFinal).catch(() => {})
        }
      }, 300)
      return
    }
    setSlots(prev => ({ ...prev, [sideTab]: value }))
    const prevTimer = compareSaveTimerRef.current[sideTab]
    if (prevTimer) clearTimeout(prevTimer)
    compareSaveTimerRef.current[sideTab] = setTimeout(() => {
      const session = getSession()
      if (!session) return
      void saveCreativeVariant(session, {
        kind: 'draft',
        scopeKey,
        slot: sideTab,
        title: `草稿${sideTab}`,
        content: slotsRef.current[sideTab],
      }).then(() => notifyVariantStatsChanged()).catch(() => {})
    }, 700)
  }

  const transferSelection = (fromSide: 'left' | 'right') => {
    if (!editable) {
      toast.info(text('当前正文为只读状态，无法摘录修改', 'Chapter is read-only'))
      return
    }
    const srcEl = fromSide === 'left' ? leftTextareaRef.current : rightTextareaRef.current
    const dstTab = fromSide === 'left' ? rightSource : leftSource
    if (!srcEl) return
    const selected = srcEl.value.slice(srcEl.selectionStart, srcEl.selectionEnd).trim()
    if (!selected) {
      toast.info(text('请先用鼠标拖选要摘录的段落或句子', 'Highlight a passage first to copy it across'))
      return
    }
    const dstCurrent = dstTab === 'final' ? finalBufferRef.current : slotsRef.current[dstTab]
    const sep = dstCurrent.trim().length > 0 ? '\n\n' : ''
    const nextDst = `${dstCurrent.replace(/\s+$/u, '')}${sep}${selected}`
    handleCompareEdit(dstTab, nextDst)
    toast.success(text(`已摘录到${tabLabel(dstTab)}`, `Copied excerpt into ${tabLabel(dstTab)}`))
  }

  const loadSlotIntoCurrent = async (sourceContent: string, label: string) => {
    if (!editable) {
      toast.info(text('当前正文为只读状态，无法替换', 'Editor is read-only'))
      return
    }
    if (!sourceContent.trim()) {
      toast.info(text('所选参考稿为空', 'Selected reference draft is empty'))
      return
    }
    await onApplySlotContent(sourceContent)
    if (activeTab === 'final') {
      setFinalBuffer(sourceContent)
    } else {
      setSlots(prev => ({ ...prev, [activeTab]: sourceContent }))
    }
    toast.success(activeTab === 'final'
      ? text(`已将${label}载入正文定稿`, `Loaded ${label} into Final prose`)
      : text(`已将${label}载入草稿${activeTab}`, `Loaded ${label} into Draft ${activeTab}`))
  }

  const slotWordCounts = CREATIVE_VARIANT_SLOTS.map(slot => ({
    slot,
    words: countDraftUnits(readTabContent(slot)),
  }))
  useFinalizeTarget({
    kind: 'draft', scopeKey,
    enabled: ready && editable && !busy && !compareOpen && onQuickFinalize
      ? CREATIVE_VARIANT_SLOTS.filter(i => readTabContent(i).trim()) : [],
    run: async slot => {
      const session = getSession()
      if (!session || !onQuickFinalize || busy || !editable || !ready || compareOpen) return
      const body = readTabContent(slot)
      if (!body.trim()) return
      if (activeTab !== slot && !await handleSwitchTab(slot, true)) return
      if (!isProjectSessionCurrent(session) || currentBodyRef.current !== body) return
      setBusy(true)
      try {
        if (syncTimerRef.current) clearTimeout(syncTimerRef.current)
        await saveCreativeVariant(session, { kind: 'draft', scopeKey, slot, title: `草稿${slot}`, content: body })
        if (!isProjectSessionCurrent(session) || currentBodyRef.current !== body) return
        setSlots(prev => ({ ...prev, [slot]: body }))
        notifyVariantStatsChanged()
        await onQuickFinalize(body)
      } catch {
        toast.error(text('草稿保存失败，未定稿', 'Draft could not be saved. Nothing was finalized.'))
      } finally {
        setBusy(false)
      }
    },
  })
  const filledDraftCount = slotWordCounts.filter(item => item.words > 0).length
  const liveFinalWords = countDraftUnits(readTabContent('final'))

  const leftText = readTabContent(leftSource)
  const rightText = readTabContent(rightSource)

  return (
    <div className="wa-draft-variants" data-comparing={compareOpen || undefined} aria-label={text('本章正文定稿与草稿 1–6', 'Chapter final prose and drafts 1–6')}>
      <div className="wa-draft-variants-row">
        <div className="wa-draft-slots" role="tablist" aria-label={text('正文定稿与草稿槽位', 'Final prose and draft slots')}>
          <button
            type="button"
            role="tab"
            aria-selected={!compareOpen ? activeTab === 'final' : (leftSource === 'final' || rightSource === 'final')}
            disabled={busy || !ready}
            className="wa-draft-slot-btn wa-draft-slot-btn--final"
            data-filled={liveFinalWords > 0 || undefined}
            data-final={Boolean(finalization || !editable) || undefined}
            onClick={() => void handleSwitchTab('final')}
          >
            <BadgeCheck size={12} className="wa-variant-tab-check" aria-hidden />
            <span>{tabLabel('final')}</span>
            <small>{liveFinalWords > 0 ? text(`${liveFinalWords.toLocaleString(locale)}字`, `${liveFinalWords}w`) : text('未定稿', 'None')}</small>
          </button>

          {slotWordCounts.map(({ slot, words }) => {
            const isFinalSource = finalization?.sourceSlot === slot
            const selected = !compareOpen ? activeTab === slot : (leftSource === slot || rightSource === slot)
            return (
              <button
                key={slot}
                type="button"
                role="tab"
                aria-selected={selected}
                disabled={busy || !ready}
                className="wa-draft-slot-btn"
                data-filled={words > 0 || undefined}
                data-final={isFinalSource || undefined}
                onClick={() => void handleSwitchTab(slot)}
              >
                <span>{variantSlotLabel('draft', slot, text)}</span>
                <small>{words > 0 ? text(`${words.toLocaleString(locale)}字`, `${words}w`) : text('空', '0')}</small>
                {isFinalSource && <Check size={11} className="wa-variant-tab-check" aria-hidden />}
              </button>
            )
          })}
        </div>

        <div className="wa-draft-variants-actions">
          <button
            type="button"
            className="wa-editor-bar-btn"
            data-active={compareOpen || undefined}
            onClick={handleToggleCompare}
            title={text('收起右侧栏，全宽双栏对比任意两篇草稿', 'Close right sidebar and compare any two drafts side by side')}
          >
            {compareOpen ? <X size={13} aria-hidden /> : <Columns2 size={13} aria-hidden />}
            {compareOpen ? text('退出对比', 'Exit Compare') : text('对比精选', 'Compare')}
          </button>
          {editable && !compareOpen && activeTab !== 'final' && (
            <button
              type="button"
              className="wa-editor-bar-btn"
              disabled={busy}
              onClick={() => void saveCurrentSlotNow(false)}
              title={text(`立即保存当前正文到草稿${activeTab}`, `Save current text to Draft ${activeTab}`)}
            >
              <Save size={13} aria-hidden />
              {text(`存为草稿${activeTab}`, `Save #${activeTab}`)}
            </button>
          )}
        </div>
      </div>

      {!compareOpen && activeTab === 'final' && editable && !currentContent.trim() && filledDraftCount > 0 && (
        <div className="wa-draft-final-banner">
          <span>{text('当前正文定稿为空，可直接编写、点「对比精选」双栏摘录，或一键载入草稿：', 'Final prose is empty. Write here, compare drafts, or load a draft:')}</span>
          <div className="wa-variants-pane-actions">
            {slotWordCounts.filter(item => item.words > 0).map(({ slot }) => (
              <button
                key={slot}
                type="button"
                className="wa-mini-btn"
                onClick={() => void loadSlotIntoCurrent(slots[slot], variantSlotLabel('draft', slot, text))}
              >
                <Copy size={11} aria-hidden /> {text(`载入草稿${slot}`, `Load #${slot}`)}
              </button>
            ))}
          </div>
        </div>
      )}

      {compareOpen && (
        <div className="wa-compare-stage" role="region" aria-label={text('双栏草稿对比精选', 'Side-by-side draft comparison')}>
          <div className="wa-compare-pane">
            <div className="wa-compare-pane-head">
              <select
                className="wa-select wa-variants-select"
                aria-label={text('选择左侧对比草稿', 'Select left comparison draft')}
                value={String(leftSource)}
                onChange={e => {
                  const next = e.target.value === 'final' ? 'final' : Number(e.target.value) as CreativeVariantSlot
                  if (next === rightSource) setRightSource(leftSource)
                  setLeftSource(next)
                }}
              >
                {ALL_COMPARE_OPTIONS.map(opt => (
                  <option key={String(opt)} value={String(opt)}>
                    {tabLabel(opt)} ({countDraftUnits(readTabContent(opt)).toLocaleString(locale)} {text('字', 'w')})
                  </option>
                ))}
              </select>
              <div className="wa-compare-pane-actions">
                <button
                  type="button"
                  className="wa-mini-btn"
                  disabled={!editable}
                  title={text('将左侧选中片段摘录到右侧草稿末尾', 'Copy selected text to right pane')}
                  onClick={() => transferSelection('left')}
                >
                  {text('摘录到右', 'Copy →')} <ArrowRight size={11} aria-hidden />
                </button>
                {editable && leftSource !== 'final' && (
                  <button
                    type="button"
                    className="wa-mini-btn"
                    disabled={busy}
                    onClick={() => void persistSlotNow(leftSource, slotsRef.current[leftSource], false)}
                  >
                    <Save size={11} aria-hidden /> {text('保存', 'Save')}
                  </button>
                )}
              </div>
            </div>
            <textarea
              ref={leftTextareaRef}
              className="wa-compare-textarea"
              readOnly={!editable}
              value={leftText}
              placeholder={text(`${tabLabel(leftSource)}暂无内容，可直接在此编写或从右侧摘录…`, `${tabLabel(leftSource)} is empty…`)}
              onChange={e => handleCompareEdit(leftSource, e.target.value)}
            />
          </div>

          <div className="wa-compare-pane">
            <div className="wa-compare-pane-head">
              <select
                className="wa-select wa-variants-select"
                aria-label={text('选择右侧对比草稿', 'Select right comparison draft')}
                value={String(rightSource)}
                onChange={e => {
                  const next = e.target.value === 'final' ? 'final' : Number(e.target.value) as CreativeVariantSlot
                  if (next === leftSource) setLeftSource(rightSource)
                  setRightSource(next)
                }}
              >
                {ALL_COMPARE_OPTIONS.map(opt => (
                  <option key={String(opt)} value={String(opt)}>
                    {tabLabel(opt)} ({countDraftUnits(readTabContent(opt)).toLocaleString(locale)} {text('字', 'w')})
                  </option>
                ))}
              </select>
              <div className="wa-compare-pane-actions">
                <button
                  type="button"
                  className="wa-mini-btn"
                  disabled={!editable}
                  title={text('将右侧选中片段摘录到左侧草稿末尾', 'Copy selected text to left pane')}
                  onClick={() => transferSelection('right')}
                >
                  <ArrowLeft size={11} aria-hidden /> {text('摘录到左', '← Copy')}
                </button>
                {editable && rightSource !== 'final' && (
                  <button
                    type="button"
                    className="wa-mini-btn"
                    disabled={busy}
                    onClick={() => void persistSlotNow(rightSource, slotsRef.current[rightSource], false)}
                  >
                    <Save size={11} aria-hidden /> {text('保存', 'Save')}
                  </button>
                )}
              </div>
            </div>
            <textarea
              ref={rightTextareaRef}
              className="wa-compare-textarea"
              readOnly={!editable}
              value={rightText}
              placeholder={text(`${tabLabel(rightSource)}暂无内容，可直接在此编写或从左侧摘录…`, `${tabLabel(rightSource)} is empty…`)}
              onChange={e => handleCompareEdit(rightSource, e.target.value)}
            />
          </div>
        </div>
      )}
    </div>
  )
}
