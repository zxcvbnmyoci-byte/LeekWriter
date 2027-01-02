import { useQuickFinalize } from './quick-finalize'
import { readNoteDraft } from '../../services/note-draft'
import { saveBookExtra } from '../../services/book-extras'
import { useNotebook, saveNotes, loadNotes, type Note } from '../../services/writer-notes'
import { projectSessionContextFromProject } from '../../shared/project-session-context'
import { useCallback, useEffect, useMemo, useState } from 'react'
import {
  AlignLeft,
  ArrowDownToLine,
  BarChart3,
  BookMarked,
  Copy,
  Lightbulb,
  Minus,
  Pin,
  Plus,
  RefreshCw,
  Replace,
  ShieldAlert,
  Sparkles,
  Trash2,
  Type,
  Wrench,
} from 'lucide-react'
import { loadBookVariantWordStats, VARIANT_STATS_EVENT } from '../../services/creative-variants'
import { formatChapterProse, scanProseWithRules } from '../../services/writer-tools'
import { buildCodexEntries, collectMentionedCodex, formatCodexSummaryMarkdown } from '../../shared/codex'
import { CREATIVE_VARIANT_SLOTS, variantKindLabel, type BookVariantWordStats } from '../../shared/creative-variants'
import { globalEventBus } from '../../shared/event-bus'
import { pluralEn } from '../../shared/plural-en'
import { useCharacterStore } from '../../stores/character-store'
import { useEditorStore } from '../../stores/editor-store'
import { useLocaleStore } from '../../stores/locale-store'
import { useProjectStore } from '../../stores/project-store'
import {
  computeTypingSpeed,
  getActiveEditorBridge,
  todayDateKey,
  useWriterAssistantStore,
  type NoteCategory,
  type WriterDrawerTab,
} from '../../stores/writer-assistant-store'
import { captureProjectSession, isProjectSessionCurrent, isProjectSessionPath } from '../project-session-gate'
import CodexHoverCard, { type CodexHoverAnchor } from './CodexHoverCard'
import { Button } from '../ui/Button'
import { toast } from '../ui/Toast'

const QUICK_PUNCTUATIONS: readonly { label: string; insert: string; back?: number }[] = [
  { label: '“ ”', insert: '“”', back: 1 },
  { label: '……', insert: '……' },
  { label: '——', insert: '——' },
  { label: '「 」', insert: '「」', back: 1 },
  { label: '《 》', insert: '《》', back: 1 },
  { label: '【 】', insert: '【】', back: 1 },
  { label: '、', insert: '、' },
  { label: '？', insert: '？' },
  { label: '！', insert: '！' },
]

const NOTE_CATEGORIES: readonly { id: NoteCategory; zh: string; en: string }[] = [
  { id: 'idea', zh: '灵感', en: 'Idea' },
  { id: 'foreshadow', zh: '伏笔', en: 'Foreshadow' },
  { id: 'quote', zh: '金句', en: 'Quote' },
  { id: 'todo', zh: '待办', en: 'Todo' },
]

function NotesTab({ projectKey }: { projectKey: string }) {
  const text = useLocaleStore(s => s.text)
  const { notes, saving, failed, lease } = useNotebook()
  const project = useProjectStore(s => s.currentProject)
  const session = projectSessionContextFromProject(project)
  const commit = async (next: Note[]) => {
    if (await saveNotes(session, next)) return true
    toast.error(text('随记未保存，请检查磁盘空间后重试。', 'Could not save notes. Check available space and retry.'))
    return false
  }

  const draftKey = JSON.stringify([project?.id, projectKey])
  const draft = project?.bookExtras?.noteDraft ?? readNoteDraft(draftKey)
  const { category, title, content } = draft
  const [temporary, setTemporary] = useState(false)
  const edit = (patch: Partial<typeof draft>) => {
    void saveBookExtra(project, 'noteDraft', { ...draft, ...patch }).then(ok => setTemporary(!ok))
  }
  const [filter, setFilter] = useState<NoteCategory | 'all'>('all')


  const projectNotes = useMemo(() => {
    return notes
      .filter(n => filter === 'all' || n.category === filter)
      .sort((a, b) => Number(b.pinned) - Number(a.pinned) || b.updatedAt - a.updatedAt)
  }, [notes, filter])

  if (failed) return <Button onClick={() => void loadNotes(session)}>{text('随记读取失败，重试', 'Retry loading notes')}</Button>
  if (!session || lease !== session.leaseId || projectKey !== session.projectPath) {
    return <p className="wa-card-meta" style={{ textAlign: 'center', padding: '16px 0' }}>{text('正在读取随记…', 'Loading notes…')}</p>
  }

  const handleAdd = async () => {
    if (!content.trim() && !title.trim()) return
    if (!await commit([{
      id: crypto.randomUUID(), updatedAt: Date.now(),
      category,
      title: title.trim() || text('灵感随记', 'Quick note'),
      content: content.trim(),
      pinned: false,
    }, ...notes])) return
    const current = useProjectStore.getState().currentProject
    if (current?.sessionLease !== session.leaseId) return
    const latest = current.bookExtras?.noteDraft ?? readNoteDraft(draftKey)
    if (latest.title === title && latest.content === content && latest.category === category) edit({ title: '', content: '' })
    toast.success(text('已记录到灵感随记', 'Saved note'))
  }

  const handleInsert = (value: string) => {
    const bridge = getActiveEditorBridge()
    if (bridge) {
      if (!bridge.insertText(value)) return
      toast.success(text('已插入到当前正文', 'Inserted into prose'))
    } else {
      void navigator.clipboard.writeText(value)
      toast.success(text('已复制到剪贴板', 'Copied to clipboard'))
    }
  }

  return (
    <>
      <div className="wa-note-form" data-note-pending={Boolean(content || title) || undefined}>
        <div style={{ display: 'flex', gap: 6 }}>
          <input
            className="wa-input"
            placeholder={text('标题（可选）', 'Title (optional)')}
            value={title}
            onChange={e => edit({ title: e.target.value })}
          />
          <select
            className="wa-select"
            style={{ width: 92, flex: 'none' }}
            value={category}
            onChange={e => edit({ category: e.target.value as NoteCategory })}
          >
            {NOTE_CATEGORIES.map(c => (
              <option key={c.id} value={c.id}>{text(c.zh, c.en)}</option>
            ))}
          </select>
        </div>
        <textarea
          className="wa-textarea"
          placeholder={text('随时记下灵光一现的情节、台词或伏笔…', 'Jot down an idea, line of dialogue, or foreshadowing…')}
          value={content}
          onChange={e => edit({ content: e.target.value })}
        />
        {temporary && <span role="alert">{text('暂存空间不足，请及时保存随记。', 'Local storage unavailable. Save your note now.')}</span>}
        <Button variant="primary" size="sm" disabled={saving || (!content.trim() && !title.trim())} onClick={handleAdd}>
          <Plus size={13} aria-hidden />{text('记一笔', 'Save note')}
        </Button>
      </div>

      <div style={{ display: 'flex', flexWrap: 'wrap', gap: 4 }}>
        <button
          type="button"
          className="wa-mini-btn"
          style={filter === 'all' ? { borderColor: 'var(--accent)', color: 'var(--accent)' } : undefined}
          onClick={() => setFilter('all')}
        >
          {text('全部', 'All')}
        </button>
        {NOTE_CATEGORIES.map(c => (
          <button
            key={c.id}
            type="button"
            className="wa-mini-btn"
            style={filter === c.id ? { borderColor: 'var(--accent)', color: 'var(--accent)' } : undefined}
            onClick={() => setFilter(c.id)}
          >
            {text(c.zh, c.en)}
          </button>
        ))}
      </div>

      {projectNotes.length === 0 ? (
        <p className="wa-card-meta" style={{ textAlign: 'center', padding: '16px 0' }}>
          {text('暂无灵感记录，在上方随手记下你的想法吧。', 'No notes yet. Capture your ideas above.')}
        </p>
      ) : (
        projectNotes.map(note => {
          const cat = NOTE_CATEGORIES.find(c => c.id === note.category)
          return (
            <div key={note.id} className="wa-card">
              <div className="wa-card-head">
                <h4 className="wa-card-title">{note.title}</h4>
                <span className="wa-chapter-badge">{cat ? text(cat.zh, cat.en) : note.category}</span>
              </div>
              {note.content && <p className="wa-card-body">{note.content}</p>}
              <div style={{ display: 'flex', justifyContent: 'flex-end', gap: 4 }}>
                <button
                  type="button"
                  className="wa-mini-btn"
                  title={note.pinned ? text('取消置顶', 'Unpin') : text('置顶', 'Pin')}
                  disabled={saving} onClick={() => void commit(notes.map(n => n.id === note.id ? { ...n, pinned: !n.pinned, updatedAt: Date.now() } : n))}
                >
                  <Pin size={11} />
                </button>
                <button
                  type="button"
                  className="wa-mini-btn"
                  title={text('插入正文', 'Insert')}
                  onClick={() => handleInsert(note.content || note.title)}
                >
                  <ArrowDownToLine size={11} />
                </button>
                <button
                  type="button"
                  className="wa-mini-btn"
                  title={text('删除', 'Delete')}
                  disabled={saving} onClick={() => void commit(notes.filter(n => n.id !== note.id))}
                >
                  <Trash2 size={11} />
                </button>
              </div>
            </div>
          )
        })
      )}
    </>
  )
}

function FormatTab() {
  const text = useLocaleStore(s => s.text)
  const fontSize = useWriterAssistantStore(s => s.fontSize)
  const lineHeight = useWriterAssistantStore(s => s.lineHeight)
  const setFontSize = useWriterAssistantStore(s => s.setFontSize)
  const setLineHeight = useWriterAssistantStore(s => s.setLineHeight)
  const dailyStats = useWriterAssistantStore(s => s.dailyStats)
  const sessionWords = useWriterAssistantStore(s => s.sessionWords)
  const sessionStartedAt = useWriterAssistantStore(s => s.sessionStartedAt)
  const characters = useCharacterStore(s => s.characters)

  const todayWords = dailyStats[todayDateKey()]?.words ?? 0
  const speed = computeTypingSpeed(sessionWords, sessionStartedAt)
  const lineHeights = [1.75, 2.0, 2.25] as const

  const handleAutoFormat = () => {
    const bridge = getActiveEditorBridge()
    if (!bridge) {
      toast.info(text('请先打开可编辑的正文章节', 'Open an editable chapter first'))
      return
    }
    const content = bridge.getContent()
    const formatted = formatChapterProse(content)
    if (formatted === content) {
      toast.info(text('排版已经很整洁了', 'Already cleanly formatted'))
      return
    }
    if (!bridge.replaceAllContent(formatted)) return
    toast.success(text('已完成一键排版（首行缩进与标点规范化）', 'Formatted paragraphs and punctuation'))
  }

  const insertIntoProse = (snippet: string, back?: number) => {
    const bridge = getActiveEditorBridge()
    if (!bridge) {
      toast.info(text('请先打开可编辑的正文章节', 'Open an editable chapter first'))
      return
    }
    bridge.insertText(snippet, back)
  }

  const handleCopyChapterProse = () => {
    const activeTab = useEditorStore.getState().tabs.find(t => t.id === useEditorStore.getState().activeTabId)
    const body = getActiveEditorBridge()?.getContent() ?? activeTab?.content ?? ''
    if (!body) {
      toast.info(text('当前章节暂无正文内容', 'No chapter prose to copy'))
      return
    }
    void navigator.clipboard.writeText(body)
      .then(() => toast.success(text('已复制本章正文', 'Chapter text copied')))
      .catch(() => toast.error(text('无法复制正文', 'Could not copy the chapter text')))
  }

  return (
    <>
      <div className="wa-card">
        <div className="wa-card-head">
          <h4 className="wa-card-title">{text('一键排版与码字状态', 'Auto Format & Speed')}</h4>
        </div>
        <div className="wa-format-btn-group">
          <Button variant="primary" size="sm" onClick={handleAutoFormat}>
            <AlignLeft size={13} aria-hidden />
            {text('一键排版', 'Auto Format')}
          </Button>
          <Button variant="secondary" size="sm" onClick={handleCopyChapterProse}>
            <Copy size={13} aria-hidden />
            {text('复制本章正文', 'Copy Prose')}
          </Button>
        </div>
        <div className="wa-speed-strip">
          <span>{text('今日码字', 'Today')} <strong>+{todayWords.toLocaleString()}</strong></span>
          <span>{text('时速', 'Speed')} <strong>{speed.toLocaleString()}</strong> {text('字/时', 'w/h')}</span>
        </div>
      </div>

      <div className="wa-card">
        <div className="wa-card-head">
          <h4 className="wa-card-title">{text('正文字号与行距', 'Font Size & Line Height')}</h4>
        </div>
        <div className="wa-font-row">
          <span className="wa-card-meta">{text('字号', 'Size')}</span>
          <div className="wa-font-controls">
            <button
              type="button"
              className="wa-editor-bar-btn"
              aria-label={text('减小字号', 'Decrease font size')}
              onClick={() => setFontSize(fontSize - 1)}
            >
              <Minus size={12} aria-hidden />
            </button>
            <span className="wa-font-readout">{fontSize}px</span>
            <button
              type="button"
              className="wa-editor-bar-btn"
              aria-label={text('增大字号', 'Increase font size')}
              onClick={() => setFontSize(fontSize + 1)}
            >
              <Plus size={12} aria-hidden />
            </button>
          </div>
        </div>
        <div className="wa-font-row">
          <span className="wa-card-meta">
            <Type size={11} aria-hidden style={{ display: 'inline', verticalAlign: '-1px', marginRight: 3 }} />
            {text('行距', 'Line height')}
          </span>
          <div className="wa-font-controls">
            {lineHeights.map(lh => (
              <button
                key={lh}
                type="button"
                className="wa-mini-btn"
                data-active={Math.abs(lineHeight - lh) < 0.05 || undefined}
                onClick={() => setLineHeight(lh)}
              >
                {lh.toFixed(2)}
              </button>
            ))}
          </div>
        </div>
      </div>

      <div className="wa-card">
        <div className="wa-card-head">
          <h4 className="wa-card-title">{text('快捷标点', 'Quick Punctuation')}</h4>
          <span className="wa-card-meta">{text('点击插入光标处', 'Click to insert')}</span>
        </div>
        <div className="wa-punct-grid">
          {QUICK_PUNCTUATIONS.map(item => (
            <button
              key={item.label}
              type="button"
              className="wa-quick-chip"
              onMouseDown={e => e.preventDefault()}
              onClick={() => insertIntoProse(item.insert, item.back)}
            >
              {item.label}
            </button>
          ))}
        </div>
      </div>

      <div className="wa-card">
        <div className="wa-card-head">
          <h4 className="wa-card-title">{text('快捷插入角色名', 'Quick Insert Cast')}</h4>
          <span className="wa-card-meta">{text(`${characters.length} 位`, `${characters.length}`)}</span>
        </div>
        {characters.length === 0 ? (
          <p className="wa-card-meta">{text('在左侧「蓝图大纲 → 人物关系」添加角色后，这里可一键插入人名。', 'Add characters in Outline → Characters to insert names with one click.')}</p>
        ) : (
          <div className="wa-punct-grid">
            {characters.slice(0, 24).map((ch, idx) => (
              <button
                key={`${ch.characterId ?? ch.name}-${idx}`}
                type="button"
                className="wa-quick-chip wa-quick-chip--char"
                onMouseDown={e => e.preventDefault()}
                onClick={() => insertIntoProse(ch.name)}
              >
                {ch.name}
              </button>
            ))}
          </div>
        )}
      </div>
    </>
  )
}

export function QuickFinalizeCard() {
  const text = useLocaleStore(s => s.text)
  const target = useQuickFinalize(s => s.target)
  const chapter = target?.scopeKey.split(':')[1]
  const label = target?.kind === 'outline' ? text('全书大纲', 'Outline')
    : target?.kind === 'blueprint'
      ? (chapter ? text(`第 ${chapter} 章细纲`, `Ch. ${chapter} plan`) : text('全书细纲', 'Book plan'))
      : chapter ? text(`第 ${chapter} 章正文`, `Ch. ${chapter} prose`) : ''
  const [zhKind, enKind] = target ? variantKindLabel(target.kind) : ['草稿', 'Draft']
  return (
    <div className="wa-card">
      <div className="wa-card-head">
        <h4 className="wa-card-title">{text('一键定稿', 'Quick finalize')}</h4>
        <span className="wa-card-meta">{label}</span>
      </div>
      <div className="wa-quick-finals">
        {CREATIVE_VARIANT_SLOTS.map(slot => (
          <button type="button" className="wa-editor-bar-btn" key={slot}
            disabled={!target?.enabled.includes(slot)}
            onClick={() => void target?.run(slot)}>
            {text(`定稿${zhKind} ${slot}`, `Finalize ${enKind} ${slot}`)}
          </button>
        ))}
      </div>
      {!target && <span className="wa-card-meta">{text('打开正文、细纲或大纲即可定稿', 'Open a chapter, blueprint or outline to finalize')}</span>}
    </div>
  )
}

function AssistTab({ chapterNumber }: { chapterNumber?: number }) {
  const text = useLocaleStore(s => s.text)
  const setGlobalSearchOpen = useWriterAssistantStore(s => s.setGlobalSearchOpen)
  const setNameGenOpen = useWriterAssistantStore(s => s.setNameGenOpen)
  const activeContent = useEditorStore(s => s.tabs.find(t => t.id === s.activeTabId)?.content ?? '')
  const characters = useCharacterStore(s => s.characters)
  const worldSetting = useProjectStore(s => s.currentProject?.novelConfig.worldSetting)
  const goldenFinger = useProjectStore(s => s.currentProject?.novelConfig.goldenFinger)
  const [codexAnchor, setCodexAnchor] = useState<CodexHoverAnchor | null>(null)

  const codexEntries = useMemo(
    () => buildCodexEntries(characters, { worldSetting, goldenFinger }),
    [characters, worldSetting, goldenFinger],
  )
  const codexMentions = useMemo(
    () => collectMentionedCodex(activeContent, codexEntries),
    [activeContent, codexEntries],
  )

  const handleCopyCodex = async () => {
    const liveContent = getActiveEditorBridge()?.getContent() ?? activeContent
    const mentions = collectMentionedCodex(liveContent, codexEntries)
    if (mentions.length === 0) {
      toast.info(text('当前正文暂未检测到已录入的角色或设定词条', 'No recorded characters or lore entries detected in this chapter yet'))
      return
    }
    try {
      await navigator.clipboard.writeText(formatCodexSummaryMarkdown(chapterNumber, mentions))
      toast.success(text(`已复制本章 ${mentions.length} 条设定摘要（Codex），可粘贴给 AI 或通过 MCP 读取`, `Copied ${mentions.length} chapter Codex entries to clipboard`))
    } catch {
      toast.error(text('复制失败，请重试', 'Could not copy. Try again.'))
    }
  }

  return (
    <>
      <QuickFinalizeCard />
      <div className="wa-card">
        <div className="wa-card-head">
          <h4 className="wa-card-title">{text('全书工具箱', 'Book Utilities')}</h4>
        </div>
        <div className="wa-assist-actions">
          <button
            type="button"
            className="wa-assist-action"
            onClick={() => setGlobalSearchOpen(true)}
          >
            <Replace size={15} className="wa-assist-action-icon" aria-hidden="true" />
            <div className="wa-assist-action-text">
              <strong>{text('全文查找与跨章替换', 'Global Find & Replace')}</strong>
              <span>{text('支持正则与全书角色一键改名（⌘⇧F）', 'Regex & whole-book rename (⌘⇧F)')}</span>
            </div>
          </button>

          <button
            type="button"
            className="wa-assist-action"
            onClick={() => setNameGenOpen(true)}
          >
            <Sparkles size={15} className="wa-assist-action-icon" aria-hidden="true" />
            <div className="wa-assist-action-text">
              <strong>{text('离线随机取名器', 'Offline Name Generator')}</strong>
              <span>{text('古风/现代/西幻人名、地名、宗门与功法', 'Names for characters, places, sects & skills')}</span>
            </div>
          </button>
        </div>
      </div>

      <div className="wa-card">
        <div className="wa-card-head">
          <h4 className="wa-card-title">
            <BookMarked size={13} aria-hidden style={{ display: 'inline', verticalAlign: '-2px', marginRight: 4 }} />
            {text('本章设定摘要（Codex）', 'Chapter Codex')}
          </h4>
          <span className="wa-chapter-badge">
            {text(`${codexMentions.length} 条`, `${codexMentions.length}`)}
          </span>
        </div>
        {codexMentions.length === 0 ? (
          <p className="wa-card-meta">
            {text('打开正文章节后，这里会自动汇总本章出现的角色状态与世界观词条，防长篇吃设定。', 'Open a chapter to list detected characters and world lore automatically.')}
          </p>
        ) : (
          <div className="wa-codex-strip-chips">
            {codexMentions.map(({ entry, count }) => (
              <button
                key={entry.id}
                type="button"
                className="wa-codex-chip"
                data-cat={entry.category}
                onClick={e => {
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
                {count > 1 && <small>×{count}</small>}
              </button>
            ))}
          </div>
        )}
        <Button variant="secondary" size="sm" onClick={() => void handleCopyCodex()}>
          <Copy size={12} aria-hidden />
          {text('一键复制本章设定摘要', 'Copy Chapter Codex')}
        </Button>
      </div>

      <CodexHoverCard
        anchor={codexAnchor}
        onMouseEnter={() => undefined}
        onMouseLeave={() => undefined}
        onClose={() => setCodexAnchor(null)}
      />
    </>
  )
}

function WordCheckerTab() {
  const text = useLocaleStore(s => s.text)
  const activeTab = useEditorStore(s => s.tabs.find(t => t.id === s.activeTabId))
  const rules = useWriterAssistantStore(s => s.customWordRules)
  const addWordRule = useWriterAssistantStore(s => s.addWordRule)
  const removeWordRule = useWriterAssistantStore(s => s.removeWordRule)

  const [newWord, setNewWord] = useState('')
  const [newReplacement, setNewReplacement] = useState('')

  const content = activeTab?.content ?? ''
  const matches = useMemo(() => scanProseWithRules(content, rules), [content, rules])

  const handleReplaceAll = (word: string, replacement: string) => {
    const bridge = getActiveEditorBridge()
    if (!bridge) {
      toast.info(text('请先打开可编辑章节', 'Open an editable chapter first'))
      return
    }
    const current = bridge.getContent()
    const next = current.split(word).join(replacement)
    if (next !== current) {
      if (!bridge.replaceAllContent(next)) return
      toast.success(text(`已将「${word}」全部替换为「${replacement}」`, `Replaced all “${word}” with “${replacement}”`))
    }
  }

  return (
    <>
      <div className="wa-card">
        <div className="wa-card-head">
          <h4 className="wa-card-title">{text('本章本地词库检测', 'Local Word Scan')}</h4>
          <span className="wa-chapter-badge">
            {matches.length === 0 ? text('无命中', 'Clean') : text(`${matches.length} 项`, `${matches.length} hits`)}
          </span>
        </div>
        {matches.length === 0 ? (
          <p className="wa-card-meta">{text('当前正文未检测到敏感词、常见错别字或自定义口癖词。', 'No matching rules found in the current chapter.')}</p>
        ) : (
          matches.map(m => (
            <div key={m.ruleId} style={{ paddingTop: 6, borderTop: '1px solid var(--rule)' }}>
              <div className="wa-card-head">
                <strong style={{ fontSize: 12.5, color: 'var(--danger)' }}>
                  {m.word} × {m.count}
                </strong>
                {m.replacement && m.replacement !== m.word && (
                  <button
                    type="button"
                    className="wa-mini-btn"
                    onClick={() => handleReplaceAll(m.word, m.replacement)}
                  >
                    {text(`替换为「${m.replacement}」`, `Replace → ${m.replacement}`)}
                  </button>
                )}
              </div>
              <p className="wa-card-meta">{m.note} · {m.sampleSnippet}</p>
            </div>
          ))
        )}
      </div>

      <div className="wa-note-form">
        <p className="wa-card-title">{text('添加自定义检测/替换词条', 'Add custom rule')}</p>
        <input
          className="wa-input"
          placeholder={text('敏感词 / 错别字 / 口癖词', 'Word to flag')}
          value={newWord}
          onChange={e => setNewWord(e.target.value)}
        />
        <input
          className="wa-input"
          placeholder={text('建议替换为（可选）', 'Replacement (optional)')}
          value={newReplacement}
          onChange={e => setNewReplacement(e.target.value)}
        />
        <Button
          variant="secondary"
          size="sm"
          disabled={!newWord.trim()}
          onClick={() => {
            addWordRule(newWord, newReplacement)
            setNewWord('')
            setNewReplacement('')
          }}
        >
          <Plus size={13} aria-hidden />{text('加入词库', 'Add rule')}
        </Button>
      </div>

      <div className="wa-card">
        <p className="wa-card-title">{text(`当前本地词库（${rules.length}）`, `Local rules (${rules.length})`)}</p>
        <div style={{ display: 'flex', flexWrap: 'wrap', gap: 5 }}>
          {rules.map(rule => (
            <span key={rule.id} className="wa-quick-chip" style={{ display: 'inline-flex', alignItems: 'center', gap: 4 }}>
              {rule.word}{rule.replacement && rule.replacement !== rule.word ? `→${rule.replacement}` : ''}
              <button
                type="button"
                style={{ border: 0, background: 'transparent', color: 'var(--ink-3)', cursor: 'pointer', padding: 0 }}
                aria-label={text('删除词条', 'Remove rule')}
                onClick={() => removeWordRule(rule.id)}
              >
                ×
              </button>
            </span>
          ))}
        </div>
      </div>
    </>
  )
}

function StatsTab({ projectKey }: { projectKey: string }) {
  const text = useLocaleStore(s => s.text)
  const locale = useLocaleStore(s => s.locale)
  const sessionLease = useProjectStore(s => s.currentProject?.sessionLease)
  const [stats, setStats] = useState<BookVariantWordStats | null>(null)
  const [loading, setLoading] = useState(true)
  const [failed, setFailed] = useState(false)

  const refresh = useCallback(async () => {
    const session = captureProjectSession(useProjectStore.getState().currentProject)
    if (!session || !isProjectSessionPath(session, projectKey)) {
      setLoading(false)
      return
    }
    setLoading(true)
    try {
      const next = await loadBookVariantWordStats(session)
      if (!isProjectSessionCurrent(session)) return
      setStats(next)
      setFailed(false)
    } catch {
      if (!isProjectSessionCurrent(session)) return
      setFailed(true)
    } finally {
      if (isProjectSessionCurrent(session)) setLoading(false)
    }
  }, [projectKey])

  useEffect(() => {
    let active = true
    queueMicrotask(() => { if (active) void refresh() })
    const offEvent = globalEventBus.on('REFRESH_RESOURCE', ({ projectSession, resources }) => {
      if (!isProjectSessionCurrent(projectSession) || !isProjectSessionPath(projectSession, projectKey)) return
      if (resources.some(r => r === 'drafts' || r === 'all')) void refresh()
    })
    const onVariantChange = () => { void refresh() }
    window.addEventListener(VARIANT_STATS_EVENT, onVariantChange)
    return () => {
      active = false
      offEvent()
      window.removeEventListener(VARIANT_STATS_EVENT, onVariantChange)
    }
  }, [projectKey, sessionLease, refresh])

  return (
    <>
      <div className="wa-card">
        <div className="wa-card-head">
          <h4 className="wa-card-title">{text('正文总字数', 'Total Prose Words')}</h4>
          <button
            type="button"
            className="wa-mini-btn"
            disabled={loading}
            onClick={() => void refresh()}
            title={text('刷新字数统计', 'Refresh word counts')}
          >
            <RefreshCw size={11} aria-hidden /> {text('刷新', 'Refresh')}
          </button>
        </div>
        {failed ? (
          <p className="wa-card-meta">{text('字数统计读取失败，请点击右上角刷新重试。', 'Could not load word counts. Click Refresh to try again.')}</p>
        ) : !stats ? (
          <p className="wa-card-meta">{text('正在统计全书字数…', 'Counting words…')}</p>
        ) : (
          <>
            <div className="wa-stat-hero">
              {stats.manuscriptTotalWords.toLocaleString(locale)}
              <small> {text('字', pluralEn(stats.manuscriptTotalWords, 'word'))}</small>
            </div>
            <div className="wa-card-meta">
              {text(
                `共 ${stats.manuscriptChapterCount} 章（已定稿 ${stats.finalizedChapterCount} 章 · 定稿正文 ${stats.finalizedManuscriptWords.toLocaleString(locale)} 字）`,
                `${stats.manuscriptChapterCount} ${pluralEn(stats.manuscriptChapterCount, 'chapter')} (${stats.finalizedChapterCount} finalized · ${stats.finalizedManuscriptWords.toLocaleString(locale)} ${pluralEn(stats.finalizedManuscriptWords, 'word')})`,
              )}
            </div>
          </>
        )}
      </div>

      {stats && (
        <div className="wa-card">
          <div className="wa-card-head">
            <h4 className="wa-card-title">{text('草稿 1–6 总字数', 'Drafts 1–6 Totals')}</h4>
            <span className="wa-chapter-badge">
              {text(`合计 ${stats.draftAllSlotsTotalWords.toLocaleString(locale)} 字`, `${stats.draftAllSlotsTotalWords.toLocaleString(locale)} total`)}
            </span>
          </div>
          <ul className="wa-stat-slot-list">
            {CREATIVE_VARIANT_SLOTS.map(slot => {
              const words = stats.draftSlotTotals[slot] ?? 0
              const chapters = stats.draftSlotChapterCounts[slot] ?? 0
              return (
                <li key={slot} className="wa-stat-slot-row">
                  <span className="wa-stat-slot-label">{text(`草稿 ${slot} 总字数`, `Draft ${slot} total`)}</span>
                  <span className="wa-stat-slot-value">
                    <strong>{words.toLocaleString(locale)}</strong>
                    <small> {text(`字 · ${chapters} 章`, `${pluralEn(words, 'word')} · ${chapters} ch.`)}</small>
                  </span>
                </li>
              )
            })}
            <li className="wa-stat-slot-row wa-stat-slot-row--final">
              <span className="wa-stat-slot-label">{text('正文定稿累计', 'Finalized drafts')}</span>
              <span className="wa-stat-slot-value">
                <strong>{stats.draftFinalizedTotalWords.toLocaleString(locale)}</strong>
                <small> {text('字', pluralEn(stats.draftFinalizedTotalWords, 'word'))}</small>
              </span>
            </li>
          </ul>
        </div>
      )}
    </>
  )
}

export default function WriterRightDrawer({ projectKey, chapterNumber }: { projectKey: string; chapterNumber?: number }) {
  const text = useLocaleStore(s => s.text)
  const drawerTab = useWriterAssistantStore(s => s.drawerTab)
  const setDrawerTab = useWriterAssistantStore(s => s.setDrawerTab)

  const tabs: readonly { id: WriterDrawerTab; zh: string; en: string; icon: typeof Lightbulb }[] = [
    { id: 'notes', zh: '灵感', en: 'Notes', icon: Lightbulb },
    { id: 'format', zh: '排版', en: 'Format', icon: AlignLeft },
    { id: 'assist', zh: '辅助', en: 'Assist', icon: Wrench },
    { id: 'checker', zh: '检测', en: 'Check', icon: ShieldAlert },
    { id: 'stats', zh: '统计', en: 'Stats', icon: BarChart3 },
  ]

  return (
    <aside className="wa-drawer" aria-label={text('作家助手右侧工具栏', 'Writer Assistant sidebar')}>
      <div className="wa-drawer-tabs" role="tablist">
        {tabs.map(tab => {
          const Icon = tab.icon
          return (
            <button
              key={tab.id}
              type="button"
              role="tab"
              className="wa-drawer-tab"
              aria-selected={drawerTab === tab.id}
              onClick={() => setDrawerTab(tab.id)}
            >
              <Icon size={15} aria-hidden />
              <span>{text(tab.zh, tab.en)}</span>
            </button>
          )
        })}
      </div>
      <div className="wa-drawer-body">
        {drawerTab === 'notes' && <NotesTab key={projectKey} projectKey={projectKey} />}
        {drawerTab === 'format' && <FormatTab />}
        {drawerTab === 'assist' && <AssistTab chapterNumber={chapterNumber} />}
        {drawerTab === 'checker' && <WordCheckerTab />}
        {drawerTab === 'stats' && <StatsTab key={projectKey} projectKey={projectKey} />}
      </div>
    </aside>
  )
}
