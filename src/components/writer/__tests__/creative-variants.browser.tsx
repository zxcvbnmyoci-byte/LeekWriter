import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { page } from 'vitest/browser'
import { setActiveProjectSessionContext } from '../../../shared/project-session-context'
import type { ProjectData } from '../../../shared/ipc-channels'
import { useProjectStore } from '../../../stores/project-store'
import CreativeVariantsWorkbench from '../CreativeVariantsWorkbench'

const session = { projectId: 'book', leaseId: 'one', projectPath: '/books/test' }
const original = useProjectStore.getState()
let root: Root
let host: HTMLDivElement
const invoke = vi.fn()

function open(leaseId: string) {
  setActiveProjectSessionContext({ ...session, leaseId })
  useProjectStore.setState({ currentProject: {
    id: session.projectId, sessionLease: leaseId, path: session.projectPath,
  } as ProjectData })
}

async function show(scopeKey: string) {
  await act(async () => root.render(
    <CreativeVariantsWorkbench kind="blueprint" scopeKey={scopeKey} projectKey={session.projectPath} />,
  ))
  await expect.element(page.getByRole('textbox')).toBeEnabled()
}

beforeEach(() => {
  host = document.createElement('div')
  document.body.append(host)
  root = createRoot(host)
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  invoke.mockReset().mockImplementation(async (channel: string, params: unknown) => {
    if (channel === 'db:creative-variants-get') return {
      slots: Object.fromEntries([1, 2, 3, 4].map(slot => [slot, { content: '' }])), finalization: null,
    }
    if (channel === 'db:creative-variant-save') return { success: true, entry: params }
    if (channel === 'db:creative-variant-finalize') return { success: true, finalization: { ...(params as object), finalizedAt: '2026-01-01 00:00:00' } }
    throw new Error(channel)
  })
  vi.stubGlobal('yauWriterAPI', { invoke })
  open(session.leaseId)
})

afterEach(async () => {
  await act(async () => root.unmount())
  host.remove()
  vi.unstubAllGlobals()
  useProjectStore.setState(original)
  setActiveProjectSessionContext(null)
})

describe('细纲候选自动保存', () => {
  it('切到全书细纲时立即保存原章节的待写内容', async () => {
    await show('chapter:2')
    await act(async () => page.getByRole('textbox').fill('第二章的伏笔'))
    await show('book')
    expect(invoke).toHaveBeenCalledWith('db:creative-variant-save',
      expect.objectContaining({ slot: 1, scopeKey: 'chapter:2', content: '第二章的伏笔' }), session.projectPath, session)
    expect((host.querySelector('textarea') as HTMLTextAreaElement).value).toBe('')
  })

  it('同目录重开后不把旧内容保存到新的会话', async () => {
    await show('chapter:2')
    await act(async () => page.getByRole('textbox').fill('旧作品内容'))
    await act(async () => open('two'))
    await show('chapter:2')
    expect((host.querySelector('textarea') as HTMLTextAreaElement).value).toBe('')
    expect(invoke.mock.calls.filter(([channel]) => channel === 'db:creative-variant-save')).toEqual([])
  })

  it('不触发失焦就定稿，先保存来源槽位，再提交定稿', async () => {
    await show('chapter:2')
    await act(async () => page.getByRole('textbox').fill('即刻定稿'))
    await act(async () => host.querySelector<HTMLButtonElement>('.wa-variants-toolbar button:last-child')!.click())
    expect(invoke.mock.calls.map(([channel]) => channel)).toEqual([
      'db:creative-variants-get', 'db:creative-variant-save', 'db:creative-variant-finalize',
    ])
  })
})
