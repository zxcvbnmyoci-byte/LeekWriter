/**
 * 导出服务 — 将小说项目导出为多种格式
 *
 * 支持：
 * - 合并 Markdown（全书合并为单个 .md）
 * - 分章 Markdown（每章一个 .md）
 * - 纯文本 TXT
 */
import { useEditorStore } from '../stores/editor-store'
import { renderMarkdownChapter } from '../shared/manuscript-export'
import { ipc } from './ipc-client'
import { requireIpcSuccess } from './ipc-result'
import { useWorkflowStore } from '../stores/workflow-store'
import { currentInterfaceLocale, useLocaleStore } from '../stores/locale-store'
import { displayedErrorMessage } from '../i18n/app-errors'
import { errorLocaleForRun } from '../i18n/core'
import type { Locale } from '../i18n/types'
import type { FileWriteCommitState, ProjectSessionContext } from '../shared/ipc-channels'
import type {
  FinalizedDraftExportAuthorityReceipt,
  FinalizedDraftExportSnapshot,
} from '../shared/contracts/backend-types'
import {
  getActiveProjectSessionContext,
  sameProjectPathKey,
  sameProjectSessionContext,
} from '../shared/project-session-context'
import type { WritingLanguage } from '../shared/writing-language'
import { randomUUID } from '../utils/id'
import { pluralEn } from '../shared/plural-en'


export type ExportFormat = 'merged-md' | 'split-md' | 'txt'

interface ExportOptions {
  format: ExportFormat
  /** 由主进程选择目录后签发的受限授权，绝不是绝对路径。 */
  grantId: string
  includeOutline?: boolean
  includeCharacters?: boolean
}

/** 导出任务冻结的项目展示数据；项目路径本身绝不作为访问凭据。 */
export interface ExportProjectSnapshot {
  introduction?: string
  id: string
  sessionLease: string
  path: string
  name: string
  novelConfig: Readonly<{
    genre: string
    targetAudience: string
    writingLanguage: WritingLanguage
  }>
}

function isProjectSessionCurrent(projectSession: ProjectSessionContext): boolean {
  return sameProjectSessionContext(projectSession, getActiveProjectSessionContext())
}

function isMatchingProjectSnapshot(
  project: ExportProjectSnapshot,
  projectSession: ProjectSessionContext,
): boolean {
  return project.id === projectSession.projectId
    && project.sessionLease === projectSession.leaseId
    && sameProjectPathKey(project.path, projectSession.projectPath)
}

function staleExportResult(locale: Locale): { success: false; error: string } {
  return {
    success: false,
    error: locale === 'en-US'
      ? 'The project session changed. This export was cancelled.'
      : '项目会话已变化，本次导出已取消',
  }
}

type ExportWriteFailureCommitState = Exclude<FileWriteCommitState, 'committed'>

function requireExportWriteSuccess(
  result: { success: boolean; commitState?: FileWriteCommitState; error?: string },
  action: string,
  fallbackMessage: string,
): void {
  try {
    requireIpcSuccess(result, action, fallbackMessage)
  } catch (error) {
    throw Object.assign(
      error instanceof Error ? error : new Error(String(error)),
      {
        commitState: result.commitState === 'unknown'
          ? 'unknown'
          : 'not_committed',
      } satisfies { commitState: ExportWriteFailureCommitState },
    )
  }
}

function exportWriteFailureCommitState(error: unknown): ExportWriteFailureCommitState | undefined {
  if (!error || typeof error !== 'object' || !('commitState' in error)) return undefined
  const value = (error as { commitState?: unknown }).commitState
  return value === 'not_committed' || value === 'unknown' ? value : undefined
}

function splitWriteDetail(
  locale: Locale,
  confirmedWritten: readonly string[],
  possiblyWritten: readonly string[],
  definitelyFailed?: string,
): string {
  const none = locale === 'en-US' ? 'none' : '无'
  const detail = locale === 'en-US'
    ? `; confirmed written: ${confirmedWritten.join(', ') || none}; possibly written: ${possiblyWritten.join(', ') || none}; definitely failed: ${definitelyFailed || none}`
    : `；已确认写入: ${confirmedWritten.join(', ') || none}；可能已写入: ${possiblyWritten.join(', ') || none}；确定写入失败: ${definitelyFailed || none}`
  if (possiblyWritten.length === 0) return detail
  return `${detail}${locale === 'en-US'
    ? '; verify possibly written files before retrying; do not retry blindly'
    : '；请先核对可能已写入的文件，不要盲目重试'}`
}

function staleSplitExportResult(
  locale: Locale,
  confirmedWritten: readonly string[],
  possiblyWritten: readonly string[] = [],
  definitelyFailed?: string,
): { success: false; error: string } {
  const stale = staleExportResult(locale)
  return {
    ...stale,
    error: `${stale.error}${splitWriteDetail(
      locale,
      confirmedWritten,
      possiblyWritten,
      definitelyFailed,
    )}`,
  }
}

function unknownSingleWriteDetail(locale: Locale, relativePath: string): string {
  return locale === 'en-US'
    ? `; ${relativePath} may have been written; verify it before retrying and do not retry blindly`
    : `；${relativePath} 可能已写入；请先核对，不要盲目重试`
}

function staleCommittedSingleExportResult(locale: Locale, relativePath: string): { success: false; error: string } {
  const stale = staleExportResult(locale)
  return {
    ...stale,
    error: `${stale.error}${locale === 'en-US'
      ? `; the exported file was already written: ${relativePath}`
      : `；导出文件已确认写入: ${relativePath}`}`,
  }
}

function changedFinalizationResult(
  locale: Locale,
  confirmedWritten: readonly string[] = [],
): { success: false; error: string } {
  const error = locale === 'en-US'
    ? 'The finalized chapters changed. Review the latest versions and confirm the export again.'
    : '定稿章节已变化，请检查最新版本并重新确认导出'
  return {
    success: false,
    error: confirmedWritten.length > 0
      ? `${error}${splitWriteDetail(locale, confirmedWritten, [])}`
      : error,
  }
}

function requireFinalizedExportSnapshot(
  value: unknown,
  text: (zhCNText: string, enUSText: string) => string,
  working = false,
): FinalizedDraftExportSnapshot[] {
  if (!Array.isArray(value)) throw new Error(text('定稿导出快照无效', 'The finalized export snapshot is invalid.'))
  const seenChapters = new Set<number>()
  const rows = value.map((candidate) => {
    if (!candidate || typeof candidate !== 'object') throw new Error(text('定稿导出快照无效', 'The finalized export snapshot is invalid.'))
    const row = candidate as Partial<FinalizedDraftExportSnapshot>
    const { draftId, chapterNumber, version, title, content, finalizationId, contentHash } = row
    if (
      typeof draftId !== 'number' || !Number.isSafeInteger(draftId) || draftId < 1
      || typeof chapterNumber !== 'number' || !Number.isSafeInteger(chapterNumber) || chapterNumber < 1
      || typeof version !== 'number' || !Number.isSafeInteger(version) || version < 1
      || typeof title !== 'string'
      || typeof content !== 'string'
      || (!working && content.trim().length === 0)
      || !(finalizationId === null
        || (typeof finalizationId === 'string' && finalizationId.trim().length > 0))
      || typeof contentHash !== 'string' || !/^[a-f0-9]{64}$/u.test(contentHash)
    ) throw new Error(text('定稿导出快照身份或正文无效', 'A chapter in the finalized export snapshot has an invalid identity or text.'))
    if (seenChapters.has(chapterNumber)) throw new Error(text(`第 ${chapterNumber} 章存在重复定稿`, `Chapter ${chapterNumber} has more than one finalized version.`))
    seenChapters.add(chapterNumber)
    return Object.freeze({
      draftId,
      chapterNumber,
      version,
      title,
      content,
      finalizationId,
      contentHash,
    })
  })
  return rows.sort((left, right) => left.chapterNumber - right.chapterNumber)
}

function exportAuthorityReceipt(
  drafts: readonly FinalizedDraftExportSnapshot[],
): FinalizedDraftExportAuthorityReceipt {
  return drafts.map(({
    draftId,
    chapterNumber,
    version,
    finalizationId,
    contentHash,
  }) => ({ draftId, chapterNumber, version, finalizationId, contentHash }))
}

/** 导出全书 */
export async function exportNovel(
  options: ExportOptions,
  project: ExportProjectSnapshot,
  projectSession: ProjectSessionContext,
): Promise<{ success: boolean; path?: string; error?: string }> {
  const uiLocale = useLocaleStore.getState().locale
  const errorLocale = errorLocaleForRun(uiLocale, currentInterfaceLocale())
  const text = (zhCNText: string, enUSText: string) => uiLocale === 'en-US' ? enUSText : zhCNText
  const writtenSplitFiles: string[] = []
  let activeWritePath: string | undefined
  if (!isMatchingProjectSnapshot(project, projectSession) || !isProjectSessionCurrent(projectSession)) {
    return staleExportResult(uiLocale)
  }

  const addLog = useWorkflowStore.getState().addLog
  addLog('info', text(
    `开始导出（${formatLabel(options.format, uiLocale)}）...`,
    `Starting export (${formatLabel(options.format, uiLocale)})...`,
  ), uiLocale)

  try {
    const frozenDrafts = requireFinalizedExportSnapshot(await ipc.invokeWithProjectSession(
      projectSession,
      'db:draft-export-snapshot',
      projectSession.projectPath,
      ...(options.format === 'txt' ? ['txt'] as const : [] as const),
    ), text, options.format === 'txt')
    const authorityReceipt = exportAuthorityReceipt(frozenDrafts)
    if (!isProjectSessionCurrent(projectSession)) return staleExportResult(uiLocale)
    const edits = options.format === 'txt' ? useEditorStore.getState().tabs.filter(tab =>
      tab.projectKey === projectSession.projectPath && tab.dirty && tab.draftId !== undefined) : []
    const introduction = project.introduction?.trim() ? project.introduction : ''
    const chapterContents = frozenDrafts.map(draft => {
      const edit = edits.find(tab => tab.draftId === draft.draftId)
      if (edit && edit.savedContent !== undefined && edit.savedContent !== draft.content) {
        throw new Error(text('正文版本已变化，请核对后再导出。', 'The draft changed. Review it before exporting.'))
      }
      const content = edit?.content ?? draft.content
      return {
      chapterNumber: draft.chapterNumber,
      title: draft.title.trim(),
      name: `chapter_${draft.chapterNumber}.md`,
      content,
      markdownContent: renderMarkdownChapter(
        draft.chapterNumber,
        draft.title.trim(),
        content,
        project.novelConfig.writingLanguage,
      ),
      }
    }).filter(ch => options.format === 'txt' || ch.content.trim())

    if (!chapterContents.some(ch => ch.content.trim())) {
      return {
        success: false,
        error: options.format === 'txt' ? text('还没有可导出的正文。', 'There is no prose to export yet.') : text('无可导出的章节（无定稿章节）', 'There are no finalized chapters to export.'),
      }
    }

    if (!isProjectSessionCurrent(projectSession)) return staleExportResult(uiLocale)
    addLog('info', text(
      `找到 ${chapterContents.length} 个章节`,
      `Found ${chapterContents.length} ${pluralEn(chapterContents.length, 'chapter')}.`,
    ), uiLocale)

    let outputPath = ''
    const projectFileStem = exportFileStem(project.name)
    const loadOutline = async (): Promise<string | null> => {
      if (!options.includeOutline) return ''
      const core = await ipc.invokeWithProjectSession(
        projectSession,
        'db:project-core-get',
        projectSession.projectPath,
      )
      if (!isProjectSessionCurrent(projectSession)) return null
      return core?.synopsis?.trim() ?? ''
    }

    switch (options.format) {
      case 'merged-md': {
        // 合并为单个 Markdown
        let content = `# ${project.name}\n\n`
        content += `> ${project.novelConfig.genre} · ${project.novelConfig.targetAudience}\n\n---\n\n`

        // 可选：包含大纲
        const outline = await loadOutline()
        if (outline === null) return staleExportResult(uiLocale)
        if (outline) {
          content += outline + '\n\n---\n\n'
        }

        // 章节内容
        if (introduction) content += introduction + '\n\n---\n\n'
        for (const ch of chapterContents) {
          content += ch.markdownContent + '\n\n---\n\n'
        }

        outputPath = `${projectFileStem}.md`
        const authorityCurrent = await ipc.invokeWithProjectSession(
          projectSession,
          'db:draft-export-authority-current',
          authorityReceipt,
          projectSession.projectPath,
        )
        if (!isProjectSessionCurrent(projectSession)) return staleExportResult(uiLocale)
        if (!authorityCurrent) return changedFinalizationResult(uiLocale)
        activeWritePath = outputPath
        const writeResult = await ipc.invoke('fs:grant-write-file', options.grantId, outputPath, content)
        requireExportWriteSuccess(
          writeResult,
          text('写入导出文件', 'Write export file'),
          text('写入导出文件失败', 'Failed to write the exported file.'),
        )
        activeWritePath = undefined
        if (!isProjectSessionCurrent(projectSession)) {
          return staleCommittedSingleExportResult(uiLocale, outputPath)
        }
        break
      }

      case 'split-md': {
        // 每章一个 Markdown
        const splitDir = `${projectFileStem}-${randomUUID()}`
        const outline = await loadOutline()
        if (outline === null) return staleExportResult(uiLocale)
        const authorityCurrent = await ipc.invokeWithProjectSession(
          projectSession,
          'db:draft-export-authority-current',
          authorityReceipt,
          projectSession.projectPath,
        )
        if (!isProjectSessionCurrent(projectSession)) return staleExportResult(uiLocale)
        if (!authorityCurrent) return changedFinalizationResult(uiLocale)
        const mkdirResult = await ipc.invoke('fs:grant-mkdir', options.grantId, splitDir)
        if (!isProjectSessionCurrent(projectSession)) return staleExportResult(uiLocale)
        requireIpcSuccess(
          mkdirResult,
          text('创建导出目录', 'Create export directory'),
          text('创建导出目录失败', 'Failed to create the export directory.'),
        )

        const files = [
          ...(outline ? [{ name: '00-outline.md', markdownContent: outline }] : []),
          ...(introduction ? [{ name: 'introduction.md', markdownContent: introduction }] : []),
          ...chapterContents,
        ]
        for (const ch of files) {
          const stillCurrent = await ipc.invokeWithProjectSession(
            projectSession,
            'db:draft-export-authority-current',
            authorityReceipt,
            projectSession.projectPath,
          )
          if (!isProjectSessionCurrent(projectSession)) {
            return staleSplitExportResult(uiLocale, writtenSplitFiles)
          }
          if (!stillCurrent) return changedFinalizationResult(uiLocale, writtenSplitFiles)
          activeWritePath = `${splitDir}/${ch.name}`
          const writeResult = await ipc.invoke('fs:grant-write-file', options.grantId, activeWritePath, ch.markdownContent)
          requireExportWriteSuccess(
            writeResult,
            text(`导出章节 ${ch.name}`, `Export chapter ${ch.name}`),
            text(`导出章节 ${ch.name} 失败`, `Failed to export chapter ${ch.name}.`),
          )
          writtenSplitFiles.push(activeWritePath)
          activeWritePath = undefined
          if (!isProjectSessionCurrent(projectSession)) {
            return staleSplitExportResult(uiLocale, writtenSplitFiles)
          }
        }

        outputPath = splitDir
        break
      }

      case 'txt': {
        // 纯文本（仅移除章节首行 Markdown 标题前缀，保留正文原始符号与分隔线）
        let content = `${project.name}\n${'='.repeat(project.name.length * 2)}\n\n`

        const outline = await loadOutline()
        if (outline === null) return staleExportResult(uiLocale)
        if (outline) content += outline + '\n\n'
        if (introduction) content += introduction + '\n\n'
        for (const ch of chapterContents) {
          const plainText = ch.markdownContent
            .replace(/^#\s+/u, '')
            .trim()

          content += `${plainText}\n\n`
        }

        outputPath = `${projectFileStem}.txt`
        const authorityCurrent = await ipc.invokeWithProjectSession(
          projectSession,
          'db:draft-export-authority-current',
          authorityReceipt,
          projectSession.projectPath,
          'txt',
        )
        if (!isProjectSessionCurrent(projectSession)) return staleExportResult(uiLocale)
        if (!authorityCurrent) return changedFinalizationResult(uiLocale)
        activeWritePath = outputPath
        const writeResult = await ipc.invoke('fs:grant-write-file', options.grantId, outputPath, content)
        requireExportWriteSuccess(
          writeResult,
          text('写入导出文件', 'Write export file'),
          text('写入导出文件失败', 'Failed to write the exported file.'),
        )
        activeWritePath = undefined
        if (!isProjectSessionCurrent(projectSession)) {
          return staleCommittedSingleExportResult(uiLocale, outputPath)
        }
        break
      }
    }

    if (!isProjectSessionCurrent(projectSession)) return staleExportResult(uiLocale)
    addLog('info', text(`导出完成: ${outputPath}`, `Export complete: ${outputPath}`), uiLocale)
    return { success: true, path: outputPath }
  } catch (error) {
    const commitState = activeWritePath
      ? exportWriteFailureCommitState(error)
      : undefined
    const possiblyWritten = activeWritePath && commitState === 'unknown'
      ? [activeWritePath]
      : []
    const definitelyFailed = activeWritePath && commitState === 'not_committed'
      ? activeWritePath
      : undefined
    if (!isProjectSessionCurrent(projectSession)) {
      if (options.format === 'split-md' && (writtenSplitFiles.length > 0 || activeWritePath)) {
        return staleSplitExportResult(
          uiLocale,
          writtenSplitFiles,
          possiblyWritten,
          definitelyFailed,
        )
      }
      const stale = staleExportResult(uiLocale)
      return activeWritePath && commitState === 'unknown'
        ? { ...stale, error: `${stale.error}${unknownSingleWriteDetail(uiLocale, activeWritePath)}` }
        : stale
    }
    const partialWriteDetail = options.format === 'split-md' && (writtenSplitFiles.length > 0 || activeWritePath)
      ? splitWriteDetail(uiLocale, writtenSplitFiles, possiblyWritten, definitelyFailed)
      : activeWritePath && commitState === 'unknown'
        ? unknownSingleWriteDetail(uiLocale, activeWritePath)
        : ''
    const errorMessage = `${displayedErrorMessage(errorLocale, error)}${partialWriteDetail}`
    addLog('error', text(`导出失败: ${errorMessage}`, `Export failed: ${errorMessage}`), uiLocale)
    return { success: false, error: errorMessage }
  }
}

/** Windows 与 POSIX 都安全的导出相对路径段，禁止项目名改变授权目录边界。 */
function exportFileStem(name: string): string {
  const normalized = Array.from(name, (character) => (
    character.charCodeAt(0) < 32 ? '_' : character
  )).join('')
    .replace(/[<>:"/\\|?*]/g, '_')
    .replace(/[. ]+$/g, '')
    .trim()
  return normalized || 'novel'
}

function formatLabel(format: ExportFormat, locale: Locale): string {
  const labels: Record<ExportFormat, readonly [string, string]> = {
    'merged-md': ['合并 Markdown', 'Merged Markdown'],
    'split-md': ['分章 Markdown', 'Split Markdown'],
    'txt': ['纯文本 TXT', 'Plain text (TXT)'],
  }
  return labels[format][locale === 'en-US' ? 1 : 0]
}
