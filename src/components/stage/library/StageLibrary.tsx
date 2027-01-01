import CopyAgentGuide from '../CopyAgentGuide'
import { useWriting } from '../../../services/agent-writing'
import InkLandscape from './InkLandscape'
import { useMemo, useState } from 'react'
import { Feather, FolderOpen, Plus } from 'lucide-react'
import { ipc } from '../../../services/ipc-client'
import { useLayoutStore } from '../../../stores/layout-store'
import { useLocaleStore } from '../../../stores/locale-store'
import { navigate } from '../../../stores/navigation/navigation-intents'
import { useProjectStore } from '../../../stores/project-store'
import { deleteCurrentProject, removeRecentProject } from '../../project-delete-action'
import { Button } from '../../ui/Button'
import { DangerConfirm } from '../../ui/DangerConfirm'
import { type MenuGroupSpec } from '../../ui/Menu'
import { Notice } from '../../ui/Notice'
import { InkDialog } from '../InkDialog'
import { useStageView } from '../use-stage-work'
import WriterStatsBanner from '../../writer/WriterStatsBanner'
import BookOverview from './BookOverview'
import ShelfBook from './ShelfBook'
import { shelfTime } from './shelf-format'
import { barsFromOverview, barsFromStages, nextStep } from './shelf-progress'
import { useShelfOverview, type ShelfBook as Book } from './use-shelf-overview'
import { pluralEn } from '../../../shared/plural-en'

type Text = (zh: string, en: string) => string

async function openProjectFolder(): Promise<void> {
  const folder = await ipc.invoke('dialog:select-folder', 'project-open')
  if (folder) await useProjectStore.getState().openProject(folder)
}

function heading(now: Date, text: Text): string {
  const hour = now.getHours()
  return hour >= 18 || hour < 5 ? text('今晚写哪一部？', 'What are we writing tonight?') : text('今天写哪一部？', 'What are we writing today?')
}

function StartActions() {
  const text = useLocaleStore(s => s.text)
  return (
    <div className="stage-starts">
      <button type="button" className="stage-start" aria-label={text('新建作品', 'New book')} onClick={() => useLayoutStore.getState().openNewProject()}>
        <span className="stage-start-icon"><Plus size={16} aria-hidden="true" /></span>
        <span className="stage-start-text"><b>{text('新建作品', 'New book')}</b><span>{text('从设定开始', 'Start from setup')}</span></span>
      </button>
      <button type="button" className="stage-start" aria-label={text('打开作品', 'Open a book')} onClick={() => void openProjectFolder()}>
        <span className="stage-start-icon"><FolderOpen size={16} aria-hidden="true" /></span>
        <span className="stage-start-text"><b>{text('打开作品', 'Open a book')}</b><span>{text('选择 .leek 作品文件', 'Choose a .leek file')}</span></span>
      </button>
      <div className="agent-entry">
        <button type="button" className="stage-start" aria-label={text('Agent MCP', 'Agent MCP')} onClick={() => navigate({ kind: 'settings', section: 'leekwriter-mcp' })}>
          <span className="stage-start-icon"><Feather size={16} aria-hidden="true" /></span>
          <span className="stage-start-text"><b>{text('Agent MCP', 'Agent MCP')}</b><span>{text('连接你的写作助手', 'Connect your writing agent')}</span></span>
        </button>
        <CopyAgentGuide compact />
      </div>
    </div>
  )
}

function LegacyImportNotice() {
  const text = useLocaleStore(s => s.text)
  const notice = useProjectStore(s => s.legacyImportNotice)
  return notice ? <Notice tone="info" title={text('导入旧项目副本', 'Import an old project copy')}>{notice}</Notice> : null
}

/** 第一次打开：书架是空的，唯一的主操作是新建作品。 */
function EmptyLibrary() {
  const text = useLocaleStore(s => s.text)
  const writing = useWriting(s => s.lock)
  const legacyImportBusy = useProjectStore(s => s.legacyImportBusy)
  return (
    <div className="stage-library-empty">
      <InkLandscape />
      <p className="stage-eyebrow">{text('作家工作台 · 我的作品', 'Writer Studio · My Books')}</p>
      <h1 className="stage-library-title">{writing ? text('换一部作品，接着写', 'Work on another book') : text('开始你的第一部作品', 'Start your first book')}</h1>
      <p className="stage-library-lede">{writing ? text('暂停 Agent 或等待写作完成，作品就会回到书架。', 'Pause or finish the writing session to return the book to your shelf.') : text('新建作品，从第一段开始。已有原稿？在新作品里先导入 TXT，再接着写。', 'Start a book here, or import an existing manuscript before you write your first chapter.')}</p>
      <Button variant="primary" size="lg" onClick={() => useLayoutStore.getState().openNewProject()}>{text('新建作品', 'New book')}</Button>
      <div className="stage-library-alt">
        <Button variant="text" size="sm" onClick={() => void openProjectFolder()}>{text('打开作品', 'Open a book')}</Button>
        <Button variant="text" size="sm" onClick={() => navigate({ kind: 'settings', section: 'leekwriter-mcp' })}>Agent MCP</Button>
        <CopyAgentGuide />
        <Button variant="text" size="sm" disabled={legacyImportBusy} onClick={() => void useProjectStore.getState().importLegacyProject()}>{text('导入旧项目副本', 'Import an old project copy')}</Button>
      </div>
      <div className="stage-library-empty-notes">
        <LegacyImportNotice />
      </div>
    </div>
  )
}

/** 书房：作家助手今日统计、快捷入口、书架与右侧作品概览。 */
export default function StageLibrary() {
  const text = useLocaleStore(s => s.text)
  const currentProject = useProjectStore(s => s.currentProject)
  const legacyBusy = useProjectStore(s => s.legacyImportBusy)
  const shelf = useShelfOverview()
  const view = useStageView()
  const now = useMemo(() => new Date(), [])
  const [removing, setRemoving] = useState<Book | null>(null)
  const [deleting, setDeleting] = useState<{ name: string; path: string } | null>(null)

  // 最近项目读到之前不下「书架是空的」的结论，老用户启动时不会先闪一下空书房。
  const listed = useProjectStore(s => s.recentProjectsLoaded)
  const books = shelf.recentProjects
  const waiting = books.length === 0 && !currentProject
  if (waiting && listed) return <EmptyLibrary />

  const selectedBook = shelf.selectedId ? books.find(book => book.id === shelf.selectedId) ?? null : null
  const config = currentProject?.novelConfig
  const manuscript = view.stages.find(status => status.stage === 'manuscript')
  const select = (book: Book) => {
    if (book.current) shelf.clearSelection()
    else if (book.id !== shelf.selectedId) book.onPreview()
  }

  const bookMenu = (book: Book): MenuGroupSpec[] => [
    { id: 'book', items: [
      book.current
        ? { id: 'continue', label: text('回到作品', 'Back to the book'), onSelect: () => navigate({ kind: 'stage' }) }
        : { id: 'open', label: text('打开作品', 'Open book'), onSelect: book.onOpen },
      { id: 'remove', label: text('从最近项目移除…', 'Remove from recent…'), onSelect: () => setRemoving(book) },
    ] },
    { id: 'danger', tone: 'danger', items: [book.current && currentProject
      ? { id: 'delete', label: text('删除作品…', 'Delete book…'), onSelect: () => setDeleting({ name: currentProject.name, path: currentProject.path }) }
      : { id: 'delete', label: text('删除作品（先打开这部作品）', 'Delete book (open it first)'), disabled: true, onSelect: () => undefined }] },
  ]

  const metaParts = config ? [
    config.genre,
    config.totalChapters > 0 ? text(`${config.totalChapters} 章`, `${config.totalChapters} ${pluralEn(config.totalChapters, 'chapter')}`) : '',
    config.wordsPerChapter > 0 ? text(`每章约 ${config.wordsPerChapter.toLocaleString('zh-CN')} 字`, `~${config.wordsPerChapter.toLocaleString('en-US')} ${pluralEn(config.wordsPerChapter, 'word')} each`) : '',
  ].filter(Boolean) : []

  const overviewCard = (() => {
    if (selectedBook) {
      return (
        <BookOverview
          mode="preview"
          name={selectedBook.name}
          meta={text(`上次打开 · ${shelfTime(selectedBook.updatedAt, now, text)}`, `Last opened · ${shelfTime(selectedBook.updatedAt, now, text)}`)}
          overview={shelf.overview}
          bars={shelf.overview.state === 'ready' ? barsFromOverview(shelf.overview, text) : null}
          primary={{ label: text(`打开《${selectedBook.name}》`, `Open “${selectedBook.name}”`), onClick: selectedBook.onOpen }}
          secondary={currentProject && (
            <Button variant="text" size="sm" className="stage-ov-back" onClick={shelf.clearSelection}>
              {text(`回到《${currentProject.name}》`, `Back to “${currentProject.name}”`)}
            </Button>
          )}
        />
      )
    }
    if (currentProject) {
      // 流程脊数据按这次打开载入完之前，不猜下一步，只回到作品。
      const next = view.stages.length > 0 ? nextStep(view.stages, view.chapters, text) : null
      return (
        <BookOverview
          mode="current"
          name={currentProject.name}
          meta={metaParts.join(' · ')}
          overview={shelf.overview}
          bars={next ? barsFromStages(view.stages, text) : null}
          primary={next
            ? { label: text(`继续写作 · ${next.label}`, `Continue · ${next.label}`), onClick: () => navigate(next.intent) }
            : { label: text('继续写作', 'Continue writing'), onClick: () => navigate({ kind: 'stage' }) }}
        />
      )
    }
    return (
      <section className="stage-ov stage-ov--hint">
        <p className="stage-eyebrow">{text('概览', 'Overview')}</p>
        <h2 className="stage-ov-title">{text('选一本书，看看写到哪里了', 'Pick a book to see how far it has come')}</h2>
      </section>
    )
  })()

  return (
    <div className="stage-lib">
      <section className="stage-lib-main">
        <header>
          <InkLandscape />
          <p className="stage-eyebrow">{text('作家工作台 · 我的作品', 'Writer Studio · My Books')}</p>
          <h1 className="stage-library-title">{heading(now, text)}</h1>
        </header>
        <WriterStatsBanner />
        <StartActions />
        <div className="stage-library-alt">
          <Button variant="text" size="sm" disabled={legacyBusy} onClick={() => void useProjectStore.getState().importLegacyProject()}>
            {text('导入旧项目副本', 'Import an old project copy')}
          </Button>
        </div>
        <LegacyImportNotice />
        {!waiting && <section className="stage-shelf" aria-labelledby="stage-shelf-title">
          <div className="stage-shelf-head">
            <h2 id="stage-shelf-title" className="stage-shelf-title">{text('书架', 'Shelf')}</h2>
            <span className="stage-shelf-hint">{text('点封面查看概览，不会打开作品', 'Select a cover to preview; nothing is opened')}</span>
          </div>
          <ul className="stage-shelf-grid" aria-label={text('最近的作品', 'Recent books')}>
            {books.map(book => (
              <ShelfBook
                key={book.id}
                book={book}
                selected={selectedBook ? book.id === selectedBook.id : book.current}
                kicker={book.current ? config?.genre || text('当前作品', 'Current') : undefined}
                figure={book.current && manuscript?.stage === 'manuscript'
                  ? manuscript.total > 0 ? `${manuscript.finalized} / ${manuscript.total}` : String(manuscript.finalized)
                  : undefined}
                caption={book.current
                  ? text(`当前作品 · ${shelfTime(book.updatedAt, now, text)}`, `Open · ${shelfTime(book.updatedAt, now, text)}`)
                  : shelfTime(book.updatedAt, now, text)}
                menu={bookMenu(book)}
                onSelect={() => select(book)}
                onOpen={() => (book.current ? navigate({ kind: 'stage' }) : book.onOpen())}
              />
            ))}
          </ul>
        </section>}
      </section>
      {!waiting && (
        <aside className="stage-lib-aside" aria-label={text('作品概览', 'Book overview')}>
          {overviewCard}
        </aside>
      )}

      <InkDialog
        open={removing !== null}
        onOpenChange={open => { if (!open) setRemoving(null) }}
        title={text(`从书架移除《${removing?.name ?? ''}》？`, `Remove “${removing?.name ?? ''}” from the shelf?`)}
        description={text('只移除书架记录，作品仍保存在原处。', 'Only the shelf record is removed. The book stays in place.')}
        footer={(
          <>
            <Button variant="secondary" onClick={() => setRemoving(null)}>{text('取消', 'Cancel')}</Button>
            <Button variant="primary" onClick={() => {
              const book = removing
              setRemoving(null)
              if (book) void removeRecentProject(book)
            }}>{text('移除记录', 'Remove entry')}</Button>
          </>
        )}
      />
      <DangerConfirm
        open={deleting !== null}
        onOpenChange={open => { if (!open) setDeleting(null) }}
        title={text(`删除《${deleting?.name ?? ''}》？`, `Delete “${deleting?.name ?? ''}”?`)}
        consequence={text('将删除整部作品，包括全部章节、设定、资料和版本历史。', 'This deletes the entire book, including all chapters, settings, references and versions.')}
        recoverability={text('删除后无法恢复。只想让它从书架上消失，请用「从最近项目移除」，文件会留在原处。', 'This cannot be undone. To only hide it from the shelf, use “Remove from recent”; the files stay.')}
        typeToConfirm={{ expected: deleting?.name ?? '', label: text('输入作品名确认', 'Type the book title to confirm') }}
        cancelLabel={text('取消', 'Cancel')}
        confirmLabel={text('删除作品', 'Delete book')}
        onConfirm={() => { if (deleting) void deleteCurrentProject(deleting) }}
      />
    </div>
  )
}
