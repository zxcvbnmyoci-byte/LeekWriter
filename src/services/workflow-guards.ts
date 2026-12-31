/** 写作前核对作品会话和已有定稿的处理状态。 */
import { useProjectStore } from '../stores/project-store'
import { useLocaleStore } from '../stores/locale-store'
import { ipc } from './ipc-client'
import type { ProjectData, ProjectSessionContext } from '../shared/ipc-channels'
import {
  projectSessionContextFromProject,
  sameProjectPathKey,
  sameProjectSessionContext,
} from '../shared/project-session-context'
import { localize } from '../i18n/core'
import type { Locale } from '../i18n/types'

import { readPostProcessStatus, getChapterFinalizeScope, getFailedStepLabels } from './workflows/workflow-utils'

export interface GuardResult {
  ok: boolean
  /** 失败时的提示语（给用户看） */
  message?: string
  /** 用于跳转引导的目标动作标识 */
  action?: 'open-config' | 'open-world-building' | 'open-blueprint'
  /** 只是还没轮到（上一章还在整理），不是出错，界面不用错误样式。 */
  pending?: true
}

function captureGuardProject(
  expectedProjectPath?: string,
  expectedProjectSession?: ProjectSessionContext,
): { project: ProjectData; projectPath: string; projectSession: ProjectSessionContext } | null {
  const project = useProjectStore.getState().currentProject
  const projectSession = projectSessionContextFromProject(project)
  if (
    !project
    || !projectSession
    || (expectedProjectPath && !sameProjectPathKey(project.path, expectedProjectPath))
    || (expectedProjectSession && !sameProjectSessionContext(expectedProjectSession, projectSession))
  ) return null
  return { project, projectPath: expectedProjectPath ?? project.path, projectSession }
}

// 设定、大纲、细纲和人物卡都是可选资料。启动前核对作品会话，避免跨书写入。
export function guardArchitectureGeneration(
  expectedProjectPath?: string,
  expectedProjectSession?: ProjectSessionContext,
  uiLocale: Locale = useLocaleStore.getState().locale,
): GuardResult {
  const captured = captureGuardProject(expectedProjectPath, expectedProjectSession)
  if (!captured) {
    return {
      ok: false,
      message: localize(uiLocale, '请先打开或新建一个项目。', 'Open or create a project first.'),
    }
  }

  return { ok: true }
}

export async function guardDirectoryGeneration(
  expectedProjectPath?: string,
  expectedProjectSession?: ProjectSessionContext,
  uiLocale?: Locale,
): Promise<GuardResult> {
  return guardArchitectureGeneration(expectedProjectPath, expectedProjectSession, uiLocale)
}

export async function guardChapterWriting(
  targetChapterNumber?: number,
  expectedProjectPath?: string,
  expectedProjectSession?: ProjectSessionContext,
  uiLocale?: Locale,
): Promise<GuardResult> {
  // 不传语言时按写出提示这一刻的界面语言，查询期间切换了语言也不会用旧语言。
  const shown = () => uiLocale ?? useLocaleStore.getState().locale
  const captured = captureGuardProject(expectedProjectPath, expectedProjectSession)
  if (!captured) {
    return {
      ok: false,
      message: localize(shown(), '请先打开或新建一个项目。', 'Open or create a project first.'),
    }
  }

  const { projectPath, projectSession } = captured
  // 跳章或前章未定稿均可写。有前章定稿时，仍检查其正在进行或失败的后处理。
  if (targetChapterNumber && targetChapterNumber > 1) {
    const prevChapter = targetChapterNumber - 1
    const prevDraftMeta = await ipc.invokeWithProjectSession(projectSession, 'db:draft-get-finalized', prevChapter, projectPath)
    if (!prevDraftMeta) return { ok: true }

    const prevScope = getChapterFinalizeScope(prevChapter)
    const prevStatus = await readPostProcessStatus(projectPath, prevScope, projectSession)
    if (prevStatus && !prevStatus.allCriticalPassed) {
      // 关键步骤都没记失败、且还有运行占着上一章：只是还没跑完。批量运行一直占着本批各章，所以必须先看有没有记失败。
      const { useWorkflowStore, workflowResourceKey } = await import('../stores/workflow-store')
      const criticalFailed = Object.values(prevStatus.steps).some(step => step.critical && !step.ok && step.error)
      const stillRunning = !criticalFailed && useWorkflowStore.getState().activeRuns.some(run => sameProjectPathKey(run.projectPath, projectPath)
        && run.resourceKeys?.includes(workflowResourceKey('chapter', prevChapter)))
      if (stillRunning) {
        return {
          ok: false,
          pending: true,
          message: localize(
            shown(),
            `第 ${prevChapter} 章已定稿，后台还在整理这一章，很快就好，请稍后再试。`,
            `Chapter ${prevChapter} is finalized and is still being processed in the background. This won't take long; try again in a moment.`,
            `第${prevChapter}章は定稿済みで、バックグラウンドでまだ整理しています。まもなく終わるので、少し待ってからもう一度お試しください。`,
          ),
        }
      }
      const failedLabels = getFailedStepLabels(prevStatus)
      return {
        ok: false,
        message: localize(
          shown(),
          `第 ${prevChapter} 章定稿后处理未完成：\n${failedLabels.map(f => `• ${f}`).join('\n')}\n\n请在「正文」打开第 ${prevChapter} 章，处理「定稿后处理」里失败的步骤。`,
          `Chapter ${prevChapter} is finalized, but some steps after finalization failed:\n${failedLabels.map(f => `• ${f}`).join('\n')}\n\nOpen Chapter ${prevChapter} in Manuscript and fix the failed steps under After finalization.`,
        ),
      }
    }
    // 如果状态文件不存在（旧版定稿）→ 兼容放行
  }

  return { ok: true }
}

// ===== Guard 4：角色卡重新生成前 → 检查蓝图是否为空 =====

/**
 * 角色卡重新生成/补齐的前置校验：
 * 不变量 1：角色卡仅允许在蓝图目录为空时重新生成，
 * 否则会破坏已有蓝图/章节的角色状态链。
 */
export async function guardCharacterRegeneration(
  expectedProjectSession?: ProjectSessionContext,
): Promise<GuardResult> {
  const captured = captureGuardProject(undefined, expectedProjectSession)
  if (!captured) {
    return {
      ok: false,
      message: localize(useLocaleStore.getState().locale, '请先打开或新建一个项目。', 'Open or create a project first.'),
    }
  }

  const blueprints = await ipc.invokeWithProjectSession(
    captured.projectSession,
    'db:blueprint-get-all',
    captured.projectPath,
  )
  if (blueprints.length > 0) {
    return {
      ok: false,
      message: localize(
        useLocaleStore.getState().locale,
        '已有章节蓝图，不能重新生成角色卡，否则现有蓝图和已写章节都会失效。\n\n要改角色，请直接编辑角色卡。',
        'Character cards cannot be regenerated while chapter blueprints exist, because that would invalidate existing blueprints and drafted chapters.\n\nEdit the character cards directly instead.',
      ),
    }
  }

  return { ok: true }
}

// ===== Guard 5：修复定稿后处理前 → 检查这一章有没有要修的步骤 =====

export async function guardRepairPostProcess(
  chapterNumber: number,
  expectedProjectPath?: string,
  expectedProjectSession?: ProjectSessionContext,
): Promise<GuardResult> {
  const text = (zhCNText: string, enUSText: string) => localize(useLocaleStore.getState().locale, zhCNText, enUSText)
  const captured = captureGuardProject(expectedProjectPath, expectedProjectSession)
  if (!captured) {
    return { ok: false, message: text('请先打开或新建一个项目。', 'Open or create a project first.') }
  }

  const maxFinalized = await ipc.invokeWithProjectSession(
    captured.projectSession,
    'db:draft-get-max-finalized-chapter',
    captured.projectPath,
  )
  if (maxFinalized === 0) {
    return { ok: false, message: text('尚无已定稿章节，无法执行修复操作。', 'No chapter has been finalized yet, so there is nothing to repair.') }
  }
  if (chapterNumber === maxFinalized) return { ok: true }

  const status = await readPostProcessStatus(captured.projectPath, getChapterFinalizeScope(chapterNumber), captured.projectSession)
  if (!status || Object.values(status.steps).some(step => !step.ok)) return { ok: true }
  return {
    ok: false,
    message: text(
      `第 ${chapterNumber} 章的定稿后处理已经全部完成，没有需要修复的步骤。`,
      `Post-processing for Chapter ${chapterNumber} has already finished, so there is no step to repair.`,
    ),
  }
}
