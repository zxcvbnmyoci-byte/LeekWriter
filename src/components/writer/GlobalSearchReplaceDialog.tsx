import { useCallback, useEffect, useRef, useState } from 'react'
import { AlertTriangle, CaseSensitive, Regex, Replace, Search, ArrowRight } from 'lucide-react'
import { notifyVariantStatsChanged } from '../../services/creative-variants'
import { ipc } from '../../services/ipc-client'
import { globalEventBus } from '../../shared/event-bus'
import {
  DEFAULT_GLOBAL_SEARCH_SCOPE,
  type GlobalSearchMatchTarget,
  type GlobalSearchResponse,
  type GlobalSearchScope,
} from '../../shared/global-search'
import { pluralEn } from '../../shared/plural-en'
import { useCharacterStore } from '../../stores/character-store'
import { readDraftBody } from '../../stores/draft-store'
import { useEditorStore } from '../../stores/editor-store'
import { useLocaleStore } from '../../stores/locale-store'
import { navigate } from '../../stores/navigation/navigation-intents'
import { openBuiltinEditor } from '../../stores/open-builtin-editor'
import { useProjectStore } from '../../stores/project-store'
import { useWriterAssistantStore } from '../../stores/writer-assistant-store'
import { captureProjectSession, isProjectSessionCurrent } from '../project-session-gate'
import { leaveSettingsThen } from '../settings/unsaved-settings'
import { InkDialog } from '../stage/InkDialog'
import { refreshStageWork } from '../stage/use-stage-work'
import { Button } from '../ui/Button'
import { toast } from '../ui/Toast'

const EMPTY_RESULT: GlobalSearchResponse = {
  totalMatches: 0,
  matchedTargets: 0,
  finalizedMatchCount: 0,
  results: [],
}

export default function GlobalSearchReplaceDialog() {
  const text = useLocaleStore(s => s.text)
  const open = useWriterAssistantStore(s => s.globalSearchOpen)
  const setOpen = useWriterAssistantStore(s => s.setGlobalSearchOpen)
  const project = useProjectStore(s => s.currentProject)

  const [query, setQuery] = useState('')
  const [replacement, setReplacement] = useState('')
  const [isRegex, setIsRegex] = useState(false)
  const [caseSensitive, setCaseSensitive] = useState(false)
  const [scope, setScope] = useState<GlobalSearchScope>(DEFAULT_GLOBAL_SEARCH_SCOPE)
  const [searching, setSearching] = useState(false)
  const [replacing, setReplacing] = useState(false)
  const [confirmingReplace, setConfirmingReplace] = useState(false)
  const [response, setResponse] = useState<GlobalSearchResponse>(EMPTY_RESULT)
  const searchSeqRef = useRef(0)

  const runSearch = useCallback(async (
    q: string,
    regexMode: boolean,
    caseMode: boolean,
    currentScope: GlobalSearchScope,
  ) => {
    const session = captureProjectSession(useProjectStore.getState().currentProject)
    if (!session || !q) {
      setResponse(EMPTY_RESULT)
      setSearching(false)
      return
    }
    const seq = ++searchSeqRef.current
    setSearching(true)
    try {
      const res = await ipc.invokeWithProjectSession(
        session,
        'db:global-search',
        { query: q, isRegex: regexMode, caseSensitive: caseMode, scope: currentScope },
        session.projectPath,
      )
      if (seq !== searchSeqRef.current || !isProjectSessionCurrent(session)) return
      setResponse(res)
    } catch {
      if (seq !== searchSeqRef.current) return
      setResponse({ ...EMPTY_RESULT, error: 'SEARCH_FAILED' })
    } finally {
      if (seq === searchSeqRef.current) setSearching(false)
    }
  }, [])

  useEffect(() => {
    if (!open || !project) return
    const timer = window.setTimeout(() => {
      void runSearch(query, isRegex, caseSensitive, scope)
    }, 180)
    return () => window.clearTimeout(timer)
  }, [open, project, query, isRegex, caseSensitive, scope, runSearch])

  const updateScope = <K extends keyof GlobalSearchScope>(key: K, value: GlobalSearchScope[K]) => {
    setConfirmingReplace(false)
    setScope(prev => ({ ...prev, [key]: value }))
  }

  const jumpToTarget = (target: GlobalSearchMatchTarget) => {
    setOpen(false)
    if (target.kind === 'prose' && target.chapterNumber !== undefined) {
      navigate({ kind: 'chapter', chapterNumber: target.chapterNumber })
      return
    }
    if (
      target.kind === 'blueprint'
      || target.id.startsWith('variant:blueprint')
      || target.id.startsWith('variant-final:blueprint')
    ) {
      if (target.chapterNumber !== undefined) {
        leaveSettingsThen(() => openBuiltinEditor('chapter-card-editor', text('章节细纲', 'Chapter blueprint'), 'chapter-card', undefined, target.chapterNumber))
      } else {
        navigate({ kind: 'stage', stage: 'blueprint' })
      }
      return
    }
    if (target.kind === 'draft-variant' && target.chapterNumber !== undefined) {
      navigate({ kind: 'chapter', chapterNumber: target.chapterNumber })
      return
    }
    if (target.kind === 'character') {
      const store = useCharacterStore.getState()
      if (target.characterId) store.setSelectedId(target.characterId)
      leaveSettingsThen(() => openBuiltinEditor('character-editor', text('人物关系', 'Characters'), 'character'))
      return
    }
    if (target.id.startsWith('thread:')) {
      leaveSettingsThen(() => openBuiltinEditor('narrative-threads-page', text('伏笔安排', 'Foreshadowing'), 'narrative-thread', 'plans'))
      return
    }
    if (
      target.id === 'outline:synopsis'
      || target.id === 'core:synopsis'
      || target.id.startsWith('variant:outline')
      || target.id.startsWith('variant-final:outline')
    ) {
      navigate({ kind: 'stage', stage: 'architecture' })
      return
    }
    navigate({ kind: 'stage', stage: 'setup' })
  }

  const handleExecuteReplace = async () => {
    const session = captureProjectSession(useProjectStore.getState().currentProject)
    if (!session || !query || replacing) return
    setReplacing(true)
    setConfirmingReplace(false)
    try {
      const res = await ipc.invokeWithProjectSession(
        session,
        'db:global-replace',
        { query, replacement, isRegex, caseSensitive, scope },
        session.projectPath,
      )
      if (!res.success) {
        toast.error(
          res.error === 'REGEX_MATCHES_EMPTY'
            ? text('正则表达式不能匹配空字符串，请修改后重试', 'Regular expression cannot match an empty string.')
            : text('批量替换失败，请检查查找条件后重试', 'Batch replace failed. Check your search query and try again.'),
        )
        return
      }

      if (res.replacedOccurrences === 0) {
        if (res.skippedFinalizedCount > 0) {
          toast.info(text(
            `匹配项均位于已定稿章节（共 ${res.skippedFinalizedCount} 处），如需替换请勾选「含已定稿章节」`,
            `${res.skippedFinalizedCount} ${pluralEn(res.skippedFinalizedCount, 'match', 'matches')} ${pluralEn(res.skippedFinalizedCount, 'is', 'are')} in finalized chapters. Enable "Include finalized" to modify them.`,
          ))
        } else {
          toast.info(text('没有可替换的内容', 'No replaceable occurrences found'))
        }
        return
      }

      // 刷新已打开的章节标签正文与项目状态
      const editorState = useEditorStore.getState()
      for (const tab of editorState.tabs) {
        if (tab.type === 'chapter' && tab.filePath && !tab.dirty && tab.projectKey === session.projectPath) {
          const fresh = await readDraftBody(tab.filePath, session.projectPath, session).catch(() => null)
          if (fresh !== null && isProjectSessionCurrent(session)) {
            useEditorStore.getState().updateTabContent(tab.id, fresh)
            useEditorStore.getState().markTabSaved(tab.id)
          }
        }
      }

      if (res.touchedResources.includes('characterCards')) {
        await useCharacterStore.getState().load(session.projectPath, session).catch(() => undefined)
      }
      if (res.touchedResources.includes('setup')) {
        const core = await ipc.invokeWithProjectSession(session, 'db:project-core-get', session.projectPath).catch(() => null)
        if (core && isProjectSessionCurrent(session)) {
          useProjectStore.setState(state => state.currentProject ? {
            currentProject: {
              ...state.currentProject,
              novelConfig: {
                ...state.currentProject.novelConfig,
                premise: core.premise,
                worldbuilding: core.worldbuilding,
                coreOutline: core.coreOutline,
                worldSetting: core.worldSetting,
                goldenFinger: core.goldenFinger,
                protagonistProfile: core.protagonistProfile,
                globalGuidance: core.globalGuidance,
              },
            },
          } : state)
        }
        globalEventBus.emit('ARCH_FILE_UPDATED', { fileName: 'synopsis.md', projectPath: session.projectPath, projectSession: session, runId: 'global-replace' })
      }
      if (res.touchedResources.length > 0) {
        globalEventBus.emit('REFRESH_RESOURCE', {
          resources: res.touchedResources,
          projectPath: session.projectPath,
          projectSession: session,
        })
      }
      notifyVariantStatsChanged()
      await refreshStageWork(text)

      const skippedHint = res.skippedFinalizedCount > 0
        ? text(`（跳过 ${res.skippedFinalizedCount} 处已定稿）`, ` (${res.skippedFinalizedCount} finalized skipped)`)
        : ''
      toast.success(text(
        `已完成全书替换：共替换 ${res.replacedOccurrences} 处（更新 ${res.updatedTargets} 个位置）${skippedHint}`,
        `Replaced ${res.replacedOccurrences} ${pluralEn(res.replacedOccurrences, 'occurrence')} across ${res.updatedTargets} ${pluralEn(res.updatedTargets, 'location')}${skippedHint}`,
      ))
      await runSearch(query, isRegex, caseSensitive, scope)
    } catch {
      toast.error(text('全书替换执行失败，请重试', 'Global replace failed. Please try again.'))
    } finally {
      setReplacing(false)
    }
  }

  const replaceableCount = scope.includeFinalized
    ? response.totalMatches
    : Math.max(0, response.totalMatches - response.finalizedMatchCount)

  const errorMessage = response.error === 'REGEX_MATCHES_EMPTY'
    ? text('正则表达式不能匹配空字符串，请补充更具体的匹配条件。', 'Regular expression cannot match an empty string.')
    : response.error === 'SEARCH_FAILED'
      ? text('全文查找失败，请确认已打开作品。', 'Search failed. Make sure a book is open.')
      : response.error
        ? text('正则表达式语法有误，请检查括号或转义符号。', 'Invalid regular expression syntax. Please check brackets or escape characters.')
        : null

  return (
    <InkDialog
      open={open}
      onOpenChange={(next) => {
        setOpen(next)
        if (!next) setConfirmingReplace(false)
      }}
      title={text('全文查找与跨章批量替换', 'Global Search & Batch Replace')}
      description={text('跨章节、大纲细纲、草稿 1–6 与角色名单实时检索，支持正则表达式与一键全书改名。', 'Search across chapters, outlines, blueprints, draft slots 1–6, and character profiles with regex and batch rename.')}
      keepOnOutsideClick={confirmingReplace}
      footer={
        <div className="wa-gsearch-footer">
          {confirmingReplace ? (
            <div className="wa-gsearch-confirm" role="alert">
              <AlertTriangle size={14} aria-hidden="true" />
              <span>
                {text(
                  `确认将 ${replaceableCount} 处「${query}」替换为「${replacement}」？此操作将直接写入数据库。`,
                  `Replace ${replaceableCount} ${pluralEn(replaceableCount, 'occurrence')} of “${query}” with “${replacement}”?`,
                )}
              </span>
              <Button variant="secondary" size="sm" onClick={() => setConfirmingReplace(false)}>
                {text('取消', 'Cancel')}
              </Button>
              <Button variant="primary" size="sm" disabled={replacing} onClick={() => void handleExecuteReplace()}>
                <Replace size={13} aria-hidden="true" />
                {replacing ? text('替换中…', 'Replacing…') : text('确认全书替换', 'Confirm Replace All')}
              </Button>
            </div>
          ) : (
            <>
              <Button variant="secondary" size="sm" onClick={() => setOpen(false)}>
                {text('关闭', 'Close')}
              </Button>
              <Button
                variant="primary"
                size="sm"
                disabled={!project || !query || replaceableCount === 0 || Boolean(errorMessage) || replacing}
                onClick={() => setConfirmingReplace(true)}
              >
                <Replace size={13} aria-hidden="true" />
                {text(
                  replaceableCount > 0 ? `一键全书替换（${replaceableCount} 处）` : '一键全书替换',
                  replaceableCount > 0 ? `Replace All (${replaceableCount})` : 'Replace All',
                )}
              </Button>
            </>
          )}
        </div>
      }
    >
      <div className="wa-gsearch-body">
        <div className="wa-gsearch-inputs">
          <div className="wa-gsearch-row">
            <label className="wa-gsearch-field">
              <span className="wa-gsearch-label">
                <Search size={12} aria-hidden="true" />
                {text('查找内容', 'Find')}
              </span>
              <input
                type="text"
                className="wa-input"
                placeholder={text('输入要查找的词句、人名或正则…', 'Enter text, character name, or regex…')}
                value={query}
                autoFocus
                onChange={e => {
                  setQuery(e.target.value)
                  setConfirmingReplace(false)
                }}
              />
            </label>
            <div className="wa-gsearch-flags" role="group" aria-label={text('匹配选项', 'Match options')}>
              <button
                type="button"
                className="wa-editor-bar-btn"
                data-active={caseSensitive || undefined}
                title={text('区分大小写', 'Match case')}
                onClick={() => {
                  setCaseSensitive(v => !v)
                  setConfirmingReplace(false)
                }}
              >
                <CaseSensitive size={14} aria-hidden="true" />
                <span>Aa</span>
              </button>
              <button
                type="button"
                className="wa-editor-bar-btn"
                data-active={isRegex || undefined}
                title={text('启用正则表达式（支持 $1 捕获组替换）', 'Use regular expression ($1 capture groups supported)')}
                onClick={() => {
                  setIsRegex(v => !v)
                  setConfirmingReplace(false)
                }}
              >
                <Regex size={14} aria-hidden="true" />
                <span>{text('正则', 'Regex')}</span>
              </button>
            </div>
          </div>

          <div className="wa-gsearch-row">
            <label className="wa-gsearch-field">
              <span className="wa-gsearch-label">
                <Replace size={12} aria-hidden="true" />
                {text('替换为', 'Replace with')}
              </span>
              <input
                type="text"
                className="wa-input"
                placeholder={text('输入替换后的内容（留空表示删除匹配项）', 'Replacement text (leave empty to delete matches)')}
                value={replacement}
                onChange={e => {
                  setReplacement(e.target.value)
                  setConfirmingReplace(false)
                }}
              />
            </label>
          </div>
        </div>

        <div className="wa-gsearch-scopes" role="group" aria-label={text('查找与替换范围', 'Search & replace scope')}>
          <label className="wa-gsearch-check">
            <input type="checkbox" checked={scope.prose} onChange={e => updateScope('prose', e.target.checked)} />
            <span>{text('正文（所有章节）', 'Manuscript chapters')}</span>
          </label>
          {scope.prose && (
            <label className="wa-gsearch-check wa-gsearch-check--warn">
              <input type="checkbox" checked={scope.includeFinalized} onChange={e => updateScope('includeFinalized', e.target.checked)} />
              <span>{text('含已定稿章节', 'Include finalized')}</span>
            </label>
          )}
          <label className="wa-gsearch-check">
            <input type="checkbox" checked={scope.outlineAndBlueprints} onChange={e => updateScope('outlineAndBlueprints', e.target.checked)} />
            <span>{text('大纲与章节细纲', 'Outline & Blueprints')}</span>
          </label>
          <label className="wa-gsearch-check">
            <input type="checkbox" checked={scope.draftVariants} onChange={e => updateScope('draftVariants', e.target.checked)} />
            <span>{text('草稿 1–6 候选', 'Draft slots 1–6')}</span>
          </label>
          <label className="wa-gsearch-check">
            <input type="checkbox" checked={scope.characters} onChange={e => updateScope('characters', e.target.checked)} />
            <span>{text('角色名单（全书角色改名）', 'Cast & profiles (rename)')}</span>
          </label>
        </div>

        {errorMessage && (
          <div className="wa-gsearch-error" role="alert">{errorMessage}</div>
        )}

        <div className="wa-gsearch-summary">
          {!query ? (
            <span>{text('输入关键词开始实时全书检索，点击结果可直接跳转到对应章节或设定页。', 'Type a query to search across your book. Click any match to jump directly.')}</span>
          ) : searching ? (
            <span>{text('正在检索全书…', 'Searching book…')}</span>
          ) : (
            <span>
              {text(
                `共找到 ${response.totalMatches} 处匹配（分布在 ${response.matchedTargets} 个位置）`,
                `Found ${response.totalMatches} ${pluralEn(response.totalMatches, 'match')} in ${response.matchedTargets} ${pluralEn(response.matchedTargets, 'location')}`,
              )}
              {response.finalizedMatchCount > 0 && !scope.includeFinalized && (
                <> · {text(
                  `其中 ${response.finalizedMatchCount} 处位于已定稿章节（默认跳过替换）`,
                  `${response.finalizedMatchCount} ${pluralEn(response.finalizedMatchCount, 'match', 'matches')} in finalized chapters (skipped by default)`,
                )}</>
              )}
            </span>
          )}
        </div>

        {query && !errorMessage && (
          <div className="wa-gsearch-results" role="list" aria-label={text('全文查找结果', 'Global search results')}>
            {response.results.length === 0 && !searching ? (
              <p className="wa-chapter-empty">{text('所选范围内没有匹配内容。', 'No matches in the selected scope.')}</p>
            ) : (
              response.results.map(target => (
                <div key={target.id} className="wa-gsearch-item" role="listitem">
                  <div className="wa-gsearch-item-head">
                    <button
                      type="button"
                      className="wa-gsearch-jump"
                      onClick={() => jumpToTarget(target)}
                    >
                      <span className="wa-gsearch-item-title">{target.label}</span>
                      {target.sublabel && <span className="wa-gsearch-item-tag" data-readonly={target.readonly || undefined}>{target.sublabel}</span>}
                      <ArrowRight size={12} aria-hidden="true" />
                    </button>
                    <span className="wa-gsearch-item-count">
                      {text(`${target.matchCount} 处`, `${target.matchCount} ${pluralEn(target.matchCount, 'hit')}`)}
                    </span>
                  </div>
                  <ul className="wa-gsearch-snippets">
                    {target.snippets.map((snippet, idx) => (
                      <li key={idx} className="wa-gsearch-snippet">
                        <span className="wa-gsearch-line-no">L{snippet.line}</span>
                        <span className="wa-gsearch-snippet-text">
                          {snippet.before}
                          <mark className="wa-gsearch-mark">{snippet.match}</mark>
                          {snippet.after}
                        </span>
                      </li>
                    ))}
                  </ul>
                </div>
              ))
            )}
          </div>
        )}
      </div>
    </InkDialog>
  )
}
