import { isProjectSessionCurrent } from '../components/project-session-gate'
import { ipc } from './ipc-client'
import { globalEventBus } from '../shared/event-bus'
import { projectSessionContextFromProject } from '../shared/project-session-context'
import { useProjectStore } from '../stores/project-store'
import { fetchChapterDrafts } from '../stores/draft-store'
import { openDraftInChapterView } from '../components/stage/chapter/chapter-tab-routing'
import { navigate } from '../stores/navigation/navigation-intents'
import { toast } from '../components/ui/Toast'
import { useLocaleStore } from '../stores/locale-store'

export interface CreateManualChapterOptions {
  /** 指定章号；不传时自动取当前最大章号 + 1 */
  chapterNumber?: number
  /** 章节标题（可选） */
  title?: string
  /** 初始正文（默认空字符串） */
  initialContent?: string
  /** 是否自动确保蓝图记录存在 */
  ensureBlueprint?: boolean
}

/**
 * 手动新建章节草稿并直接打开编辑（作家助手核心体验：无需经过 AI 生成，点一下即可开写）。
 */
export async function createAndOpenManualChapter(options: CreateManualChapterOptions = {}): Promise<number | null> {
  const project = useProjectStore.getState().currentProject
  const session = projectSessionContextFromProject(project)
  const text = useLocaleStore.getState().text
  if (!project || !session) {
    toast.error(text('请先打开一部作品', 'Open a book first'))
    return null
  }

  try {
    const result = await ipc.invokeWithProjectSession(session, 'db:manual-chapters-create', {
      chapters: [{ title: options.title ?? '', content: options.initialContent ?? '' }],
      chapterNumber: options.chapterNumber,
      ensureBlueprint: options.ensureBlueprint,
      language: useLocaleStore.getState().locale === 'en-US' ? 'en' : 'zh',
    }, session.projectPath)
    if (!result.success) throw new Error(result.error)
    const { firstChapter: chapterNumber, firstTitle: title } = result
    if (!isProjectSessionCurrent(session)) return chapterNumber

    globalEventBus.emit('REFRESH_RESOURCE', {
      resources: ['drafts', 'blueprints'],
      projectPath: session.projectPath,
      projectSession: session,
    })

    const drafts = await fetchChapterDrafts(chapterNumber, session)
    if (!isProjectSessionCurrent(session)) return chapterNumber
    const created = drafts.find(d => d.id === result.firstId)
    if (created) {
      await openDraftInChapterView(created, title, session)
    } else {
      navigate({ kind: 'chapter', chapterNumber })
    }
    return chapterNumber
  } catch (error) {
    console.warn('[LeekWriter] Manual chapter creation failed', error)
    toast.error(text('创建章节失败', 'Failed to create chapter'))
    return null
  }
}
