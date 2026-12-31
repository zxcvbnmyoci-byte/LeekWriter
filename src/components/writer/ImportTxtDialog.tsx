import { isProjectSessionCurrent } from '../project-session-gate'
import { splitDocumentIntoChapters, type ImportKind } from '../../shared/manuscript-import'
import { useEffect, useMemo, useRef, useState } from 'react'
import { FileUp, FileText, FileCode2, CheckCircle2 } from 'lucide-react'
import { ipc } from '../../services/ipc-client'
import { globalEventBus } from '../../shared/event-bus'
import { countDraftUnits } from '../../shared/draft-units'
import { projectSessionContextFromProject } from '../../shared/project-session-context'
import { useLayoutStore } from '../../stores/layout-store'
import { useLocaleStore } from '../../stores/locale-store'
import { useProjectStore } from '../../stores/project-store'
import { navigate } from '../../stores/navigation/navigation-intents'
import { InkDialog } from '../stage/InkDialog'
import { Button } from '../ui/Button'
import { toast } from '../ui/Toast'
import { pluralEn } from '../../shared/plural-en'

const MAX_IMPORT_BYTES = 20 * 1024 * 1024 // 20 MB
const MAX_IMPORT_CHAPTERS = 3000

function detectKind(fileName: string): ImportKind | null {
  const lower = fileName.toLowerCase()
  if (lower.endsWith('.md') || lower.endsWith('.markdown')) return 'markdown'
  if (lower.endsWith('.txt')) return 'txt'
  return null
}

/** 自动识别 UTF-16 / UTF-8 / GB18030(GBK) 编码读取单文件内容 */
async function decodeTextFile(file: File): Promise<string> {
  const buffer = await file.arrayBuffer()
  const bytes = new Uint8Array(buffer)
  if (bytes.length >= 2 && ((bytes[0] === 0xff && bytes[1] === 0xfe) || (bytes[0] === 0xfe && bytes[1] === 0xff))) {
    return new TextDecoder(bytes[0] === 0xff ? 'utf-16le' : 'utf-16be').decode(buffer)
  }
  try {
    return new TextDecoder('utf-8', { fatal: true }).decode(buffer)
  } catch {
    try {
      return new TextDecoder('gb18030').decode(buffer)
    } catch {
      return new TextDecoder('utf-8').decode(buffer)
    }
  }
}

export default function ImportTxtDialog({ open, onClose }: { open: boolean; onClose: () => void }) {
  const text = useLocaleStore(s => s.text)
  const currentProject = useProjectStore(s => s.currentProject)
  const txtInputRef = useRef<HTMLInputElement>(null)
  const mdInputRef = useRef<HTMLInputElement>(null)

  const [allowed, setAllowed] = useState<boolean | null>(null)
  useEffect(() => {
    const session = projectSessionContextFromProject(currentProject)
    let live = true
    if (open && session) void ipc.invokeWithProjectSession(session, 'db:can-import-text', session.projectPath)
      .then(ok => { if (live) setAllowed(ok === true) })
      .catch(() => { if (live) setAllowed(false) })
    return () => { live = false; setAllowed(null) }
  }, [open, currentProject])

  const [autoSplit, setAutoSplit] = useState(true)
  const selectionVersion = useRef(0)
  const [selectedFile, setSelectedFile] = useState<{ name: string; kind: ImportKind; content: string } | null>(null)
  const { chapters, introduction } = useMemo(() => selectedFile
    ? splitDocumentIntoChapters(selectedFile.content, selectedFile.name, selectedFile.kind, autoSplit)
    : { chapters: [], introduction: '' }, [selectedFile, autoSplit])
  const [importing, setImporting] = useState(false)

  const clearInputs = () => {
    if (txtInputRef.current) txtInputRef.current.value = ''
    if (mdInputRef.current) mdInputRef.current.value = ''
  }

  const handleFileSelected = async (fileList: FileList | null, forcedKind?: ImportKind) => {
    if (!fileList?.length) return
    if (fileList.length > 1) {
      clearInputs()
      toast.info(text('每次仅支持导入单个 TXT 或 Markdown 文件。', 'Only one TXT or Markdown file can be imported.'))
      return
    }
    const file = fileList[0]
    const kind = forcedKind ?? detectKind(file.name)
    if (!kind) {
      clearInputs()
      toast.error(text('仅支持单个 .txt、.md 或 .markdown 文件。', 'Only a single .txt, .md, or .markdown file is supported.'))
      return
    }
    if (file.size > MAX_IMPORT_BYTES) {
      clearInputs()
      toast.error(text('单个导入文件不能超过 20 MB。', 'The file must be 20 MB or smaller.'))
      return
    }

    const version = ++selectionVersion.current
    setSelectedFile(null)
    try {
      const content = await decodeTextFile(file)
      if (version !== selectionVersion.current) return
      const parsed = splitDocumentIntoChapters(content, file.name, kind, autoSplit)
      if (parsed.chapters.length > MAX_IMPORT_CHAPTERS) {
        clearInputs()
        toast.error(text(`分章数超过上限（最多 ${MAX_IMPORT_CHAPTERS} 章）。`, `Chapter count exceeds limit (${MAX_IMPORT_CHAPTERS}).`))
        return
      }
      setSelectedFile({ name: file.name, kind, content })
    } catch {
      if (version !== selectionVersion.current) return
      clearInputs()
      toast.error(text('读取文件失败，请重新选择文件。', 'Could not read the file. Please select it again.'))
    }
  }

  const handleReset = () => {
    selectionVersion.current++
    setSelectedFile(null)
    clearInputs()
  }

  const handleClose = () => {
    if (importing) return
    handleReset()
    onClose()
  }

  const handleImport = async () => {
    const session = projectSessionContextFromProject(currentProject)
    if (!currentProject || !session) {
      toast.info(text('请先打开或新建一部作品，再导入原稿。', 'Please open or create a book first, then import your manuscript.'))
      useLayoutStore.getState().openNewProject()
      return
    }
    if (!allowed || !totalWords) return
    if (chapters.length > MAX_IMPORT_CHAPTERS) {
      toast.error(text(`分章数超过上限（最多 ${MAX_IMPORT_CHAPTERS} 章）。`, `Chapter count exceeds limit (${MAX_IMPORT_CHAPTERS}).`))
      return
    }

    setImporting(true)
    try {
      const result = await ipc.invokeWithProjectSession(session, 'db:manual-chapters-create', {
        initialImport: true,
        introduction,
        chapters: chapters.map(({ chapterNumber, title, content }) => ({ chapterNumber, title, content })),
        language: useLocaleStore.getState().locale === 'en-US' ? 'en' : 'zh',
      }, session.projectPath)
      if (!result.success) {
        if (result.error.includes('BOOK_ALREADY_STARTED')) setAllowed(false)
        throw new Error(result.error)
      }
      const importedCount = chapters.length
      const kindLabel = selectedFile?.kind === 'markdown' ? 'Markdown' : 'TXT'
      handleReset()
      onClose()
      if (!isProjectSessionCurrent(session)) return

      const book = useProjectStore.getState().currentProject
      if (book && introduction) {
        useProjectStore.setState({ currentProject: {
          ...book, bookExtras: { ...book.bookExtras, introduction: { content: introduction } },
        } })
      }
      globalEventBus.emit('REFRESH_RESOURCE', {
        resources: ['drafts', 'blueprints'],
        projectPath: session.projectPath,
        projectSession: session,
      })

      toast.success(text(
        `成功导入 ${kindLabel}（${importedCount} 章）到《${currentProject.name}》`,
        `Imported ${kindLabel} (${importedCount} ${pluralEn(importedCount, 'chapter')}) into “${currentProject.name}”`,
      ))
      useLayoutStore.getState().setSidebarView('project')
      navigate({ kind: 'chapter', chapterNumber: result.firstChapter })
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error)
      if (message.includes('BOOK_ALREADY_STARTED')) {
        setAllowed(false)
        toast.error(text('这部作品已开始创作，不能再导入原稿。请新建作品后导入。', 'Writing has started. Import your manuscript into a new book instead.'))
      } else {
        console.warn('[LeekWriter] Manuscript import failed', error)
        toast.error(text('导入原稿失败', 'Failed to import manuscript'))
      }
    } finally {
      setImporting(false)
    }
  }

  const emptyChapters = chapters.flatMap(ch => ch.wordCount ? [] : [ch.chapterNumber])
  const totalWords = chapters.reduce((sum, ch) => sum + ch.wordCount, 0)

  return (
    <InkDialog
      open={open}
      onOpenChange={next => { if (!next) handleClose() }}
      title={text('导入 TXT / Markdown 原稿', 'Import TXT / Markdown')}
      description={text(
        '文件仅在本机读取，自动识别 UTF-8 / UTF-16 / GBK 编码。TXT 与 Markdown 均仅支持导入单个文件，且仅在尚未开始写正文前可用。',
        'Local offline import with UTF-8 / UTF-16 / GBK detection. Import a single TXT or Markdown file before writing begins.',
      )}
      footer={(
        <>
          <Button variant="secondary" disabled={importing} onClick={handleClose}>{text('取消', 'Cancel')}</Button>
          <Button
            variant="primary"
            disabled={!allowed || importing || !totalWords || chapters.length > MAX_IMPORT_CHAPTERS}
            onClick={() => void handleImport()}
          >
            <CheckCircle2 size={14} aria-hidden />
            {importing
              ? text('正在导入…', 'Importing…')
              : chapters.length ? text(`导入 ${chapters.length} 章`, `Import ${chapters.length} ${pluralEn(chapters.length, 'chapter')}`)
                : text('确认导入', 'Import')}
          </Button>
        </>
      )}
    >
      <div className="txt-import">
        {currentProject && <strong>{text(`导入到《${currentProject.name}》`, `Import into ${currentProject.name}`)}</strong>}
        {!currentProject ? <p>{text('请先新建或打开尚未创作正文的作品。', 'Create or open a book without drafts first.')}</p>
          : allowed === false ? <p role="alert">{text('这部作品已开始创作，不能再导入原稿。请新建作品后导入。', 'Writing has started. Import your manuscript into a new book instead.')}</p>
          : <p>{text('仅支持选择单个 TXT 或 Markdown 文件（20 MB 以内）。导入或保存过正文草稿后，将不能再次导入。', 'Select a single TXT or Markdown file (up to 20 MB). Import is permanently closed once a draft is saved.')}</p>}

        <input
          ref={txtInputRef}
          type="file"
          accept=".txt,text/plain"
          style={{ display: 'none' }}
          onChange={e => void handleFileSelected(e.target.files, 'txt')}
        />
        <input
          ref={mdInputRef}
          type="file"
          accept=".md,.markdown,text/markdown,text/plain"
          style={{ display: 'none' }}
          onChange={e => void handleFileSelected(e.target.files, 'markdown')}
        />

        <div className="txt-source">
          <Button variant={!selectedFile ? 'primary' : 'secondary'} disabled={!allowed || importing} onClick={() => txtInputRef.current?.click()}>
            <FileUp size={14} aria-hidden />
            {text('导入单个 TXT', 'Choose TXT file')}
          </Button>
          <Button variant="secondary" disabled={!allowed || importing} onClick={() => mdInputRef.current?.click()}>
            <FileCode2 size={14} aria-hidden />
            {text('导入单个 Markdown', 'Choose Markdown file')}
          </Button>

          <label>
            <input
              type="checkbox"
              checked={autoSplit}
              disabled={importing}
              onChange={e => setAutoSplit(e.target.checked)}
            />
            {text('按原稿章号分章，开头的内容放入「导言」', 'Keep chapter numbers and place opening material in an introduction')}
          </label>
        </div>

        {selectedFile && (
          <div className="txt-preview">
            <div className="txt-summary">
              <span>
                {selectedFile.kind === 'markdown' ? <FileCode2 size={16} aria-hidden /> : <FileText size={16} aria-hidden />}
                {' '}{selectedFile.name}
              </span>
              <strong>{text(`${chapters.length} 章 · ${totalWords.toLocaleString()} 字`, `${chapters.length} ch · ${totalWords.toLocaleString()} ${pluralEn(totalWords, 'word')}`)}</strong>
            </div>
            {!totalWords ? <p role="alert">{text('未发现正文，请选择含有正文的原稿。此次不会占用导入机会。', 'No prose found. Choose a manuscript with text. This does not use your import opportunity.')}</p>
              : emptyChapters.length > 0 && <p>{text(
                `共 ${emptyChapters.length} 个空章（${emptyChapters.slice(0, 12).join('、')}${emptyChapters.length > 12 ? '…' : ''}）。导入时保留原章号。`,
                `${emptyChapters.length} empty ${pluralEn(emptyChapters.length, 'chapter')} (${emptyChapters.slice(0, 12).join(', ')}${emptyChapters.length > 12 ? '…' : ''}). Check the split. Empty chapters will be kept.`,
              )}</p>}
            <div className="txt-chapters">
              {introduction && (
                <div>
                  <span>{text('导言（不占章号）', 'Introduction (unnumbered)')}</span>
                  <span>{countDraftUnits(introduction).toLocaleString()} {text('字', 'w')}</span>
                </div>
              )}
              {chapters.slice(0, 50).map(ch => (
                <div key={ch.chapterNumber}>
                  <span>{/^(?:第\s*[一二三四五六七八九十百千万零〇两\d０-９]+\s*[章节回集]|Chapter\s+[\d０-９]+)$/i.test(ch.title)
                    ? ch.title
                    : text(`第 ${ch.chapterNumber} 章 · ${ch.title}`, `Chapter ${ch.chapterNumber} · ${ch.title}`)}</span>
                  <span>{ch.wordCount ? `${ch.wordCount.toLocaleString()} ${text('字', 'w')}` : text('空章', 'Empty chapter')}</span>
                </div>
              ))}
              {chapters.length > 50 && (
                <p>
                  {text(`… 以及其余 ${chapters.length - 50} 章`, `… and ${chapters.length - 50} more ${pluralEn(chapters.length - 50, 'chapter')}`)}
                </p>
              )}
            </div>
          </div>
        )}
      </div>
    </InkDialog>
  )
}
