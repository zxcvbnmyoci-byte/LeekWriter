import { stageNotice } from '../../services/workflows/stage-notice'
import { createHash } from 'node:crypto'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { useWorkflowStore } from '../workflow-store'
import { useProjectStore } from '../project-store'
import { useLocaleStore } from '../locale-store'
import { createFinalizeWorkflow } from '../../services/workflows/chapter-workflow'

const finalizationClient = vi.hoisted(() => ({ commitFinalizationSnapshot: vi.fn() }))
vi.mock('../../services/finalization-client', () => finalizationClient)

const projectPath = 'C:\\finalize-notice'
const session = Object.freeze({ projectId: 'finalize-notice', leaseId: 'lease-finalize-notice', projectPath })
const content = '雨停了，钟声又响。'
const contentHash = createHash('sha256').update(content).digest('hex')
const source = { draftId: 41, finalizationId: 'finalization-4', chapterNumber: 4, contentHash }

let invoke: ReturnType<typeof vi.fn>

function stubIpc() {
  invoke = vi.fn(async (channel: string) => {
    if (channel === 'window:notify-stage') return { shown: true }
    if (channel === 'skills:list-user') return []
    throw new Error(`Unexpected local finalization IPC: ${channel}`)
  })
  vi.stubGlobal('window', { leekWriterAPI: { invoke, on: vi.fn(() => () => {}), once: vi.fn() } })
}

beforeEach(() => {
  finalizationClient.commitFinalizationSnapshot.mockResolvedValue({
    success: true, committed: true, finalizationId: source.finalizationId, contentHash, contentRevision: 2, draftId: source.draftId, publicationStatus: 'published',
  })
  useWorkflowStore.setState({ activeRuns: [], history: [], globalLogs: [], waitingRuns: {}, currentRun: null, waitingForConfirm: false, waitingAfterStepIndex: -1 })
  useProjectStore.setState({
    currentProject: { id: session.projectId, name: 'Notice', path: projectPath, sessionLease: session.leaseId, novelConfig: {} } as never,
  })
  useLocaleStore.setState({ locale: 'zh-CN', initialized: true })
})

const finalize = () => createFinalizeWorkflow({
  projectPath, chapterNumber: 4, chapterTitle: '钟声', draftPath: 'ai-novel://draft/41', draftContent: content,
  snapshot: Object.freeze({ tabId: 'draft-41', projectPath, projectSession: session, draftId: 41, chapterNumber: 4, chapterTitle: '钟声', content, contentRevision: 2 }),
}, session)

const notices = () => invoke.mock.calls.filter(([channel]) => channel === 'window:notify-stage').map(([, notice]) => notice)

describe('本地定稿和旧后处理记录的通知', () => {
  it.each(['zh-CN', 'en-US'] as const)('本地定稿不请求模型或知识库 %s', async locale => {
    useLocaleStore.setState({ locale, initialized: true })
    stubIpc()
    await useWorkflowStore.getState().startWorkflow(finalize())
    expect(useWorkflowStore.getState().history[0].status).toBe('completed')
    expect(finalizationClient.commitFinalizationSnapshot).toHaveBeenCalledWith(expect.objectContaining({ content }))
    expect(invoke.mock.calls.map(([channel]) => channel)).not.toContain('kb:import-text')
    expect(invoke.mock.calls.some(([channel]) => channel.startsWith('finalization-generation:'))).toBe(false)
    expect(notices()).toEqual([locale === 'zh-CN'
      ? { title: '第 4 章定稿完成', body: '回到LeekWriter查看结果。' }
      : { title: 'Chapter 4 finalization finished', body: 'Return to LeekWriter to see the result.' }])
  })

  it('旧工作流仍能准确显示未完成步骤数', () => {
    const notice = { stage: 'finalize', chapterNumber: 4 } as const
    const run = { status: 'completed' as const, steps: [] }
    const failed = { ok: false }
    expect(stageNotice('zh-CN', notice, run, { finalizePostProcess: { steps: { kb_import: failed } } })?.title)
      .toBe('第 4 章已定稿，有一步没完成')
    expect(stageNotice('en-US', notice, run, { finalizePostProcess: { steps: { kb_import: failed, chapter_notes: failed } } })?.title)
      .toBe("Chapter 4 finalized, but 2 steps didn't finish")
  })
})
