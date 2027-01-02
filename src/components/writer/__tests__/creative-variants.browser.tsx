import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { page } from 'vitest/browser'
import { setActiveProjectSessionContext } from '../../../shared/project-session-context'
import type { ProjectData } from '../../../shared/ipc-channels'
import { useProjectStore } from '../../../stores/project-store'
import { QuickFinalizeCard } from '../WriterRightDrawer'
import DraftVariantsBar from '../DraftVariantsBar'
import '../writer-assistant.css'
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
      slots: Object.fromEntries([1, 2, 3, 4, 5, 6].map(slot => [slot, { content: '' }])), finalization: null,
    }
    if (channel === 'db:creative-variant-save') return { success: true, entry: params }
    if (channel === 'db:creative-variant-finalize') return { success: true, finalization: { ...(params as object), finalizedAt: '2026-01-01 00:00:00' } }
    throw new Error(channel)
  })
  vi.stubGlobal('leekWriterAPI', { invoke })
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

it.each(['outline', 'blueprint'] as const)('辅助面板能直接选第六份 %s 定稿，保留空位', async kind => {
  const scopeKey = kind === 'outline' ? 'book' : 'chapter:2'
  invoke.mockResolvedValueOnce({ slots: { 1: { content: '首稿' }, 6: { content: '风暴来临' } } })
  await act(async () => root.render(<>
    <CreativeVariantsWorkbench kind={kind} scopeKey={scopeKey} projectKey={session.projectPath} />
    <QuickFinalizeCard />
  </>))
  const buttons = host.querySelectorAll<HTMLButtonElement>('.wa-quick-finals button')
  expect(buttons).toHaveLength(6)
  expect(buttons[4].disabled).toBe(true)
  expect(buttons[5].disabled).toBe(false)
  if (kind === 'blueprint') expect(host.querySelector('textarea')!.offsetHeight).toBeGreaterThanOrEqual(400)
  await act(async () => buttons[5].click())
  expect(invoke).toHaveBeenCalledWith('db:creative-variant-finalize',
    expect.objectContaining({ sourceSlot: 6, scopeKey, kind, content: '风暴来临' }), session.projectPath, session)
  expect(host.querySelector('textarea')!.value).toBe('风暴来临')
})

it('重开正文时识别草稿五，直接定稿草稿六，不能误写第一份', async () => {
  const body = { current: '第五版' }
  const onQuickFinalize = vi.fn(async () => {})
  invoke.mockResolvedValueOnce({ slots: { 1: { content: '保留' }, 5: { content: '第五版' }, 6: { content: '第六版' } } })
  await act(async () => root.render(<>
    <DraftVariantsBar chapterNumber={5} projectKey={session.projectPath} editable currentContent={body.current}
      currentBodyRef={body} onApplySlotContent={async value => { body.current = value }} onQuickFinalize={onQuickFinalize} />
    <QuickFinalizeCard />
  </>))
  expect(host.querySelector('.wa-draft-slot-btn[aria-selected="true"]')?.textContent).toContain('草稿5')
  await act(async () => host.querySelectorAll<HTMLButtonElement>('.wa-quick-finals button')[5].click())
  expect(onQuickFinalize).toHaveBeenCalledWith('第六版')
  expect(invoke.mock.calls.filter(([key]) => key === 'db:creative-variant-save').map(([, params]) => params.slot)).toEqual([5, 6])
})

it('双栏对比编辑许愿正文后直接卸载，仍会将正文修改同步回编辑器而不丢稿', async () => {
  const body = { current: '初始正文' }
  const onApplySlotContent = vi.fn(async (value: string) => { body.current = value })
  invoke.mockResolvedValueOnce({ mainDraftId: 9, slots: { 1: { content: '备选一' } }, finalization: null })
  await act(async () => root.render(
    <DraftVariantsBar draftId={9} chapterNumber={1} projectKey={session.projectPath} editable currentContent={body.current}
      currentBodyRef={body} onApplySlotContent={onApplySlotContent} />,
  ))
  await act(async () => host.querySelectorAll<HTMLButtonElement>('.wa-draft-slot-btn')[1].click())
  const leftTextarea = host.querySelectorAll<HTMLTextAreaElement>('.wa-compare-textarea')[0]
  expect(leftTextarea.value).toBe('初始正文')
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value')!.set!.call(leftTextarea, '对比模式里改过的正文')
    leftTextarea.dispatchEvent(new Event('input', { bubbles: true }))
  })
  await act(async () => root.unmount())
  expect(onApplySlotContent).toHaveBeenCalledWith('对比模式里改过的正文')
  expect(body.current).toBe('对比模式里改过的正文')
})

it('大纲种子晚于槽位查询返回时，仍会自动填充空槽位 1，且辅助按钮名称随页面类型变化', async () => {
  await act(async () => root.render(<>
    <CreativeVariantsWorkbench kind="outline" scopeKey="book" projectKey={session.projectPath} initialSeedContent="" />
    <QuickFinalizeCard />
  </>))
  await expect.element(page.getByRole('textbox')).toBeEnabled()
  expect((host.querySelector('textarea') as HTMLTextAreaElement).value).toBe('')
  expect(host.querySelectorAll<HTMLButtonElement>('.wa-quick-finals button')[0].textContent).toBe('定稿大纲 1')

  await act(async () => root.render(<>
    <CreativeVariantsWorkbench kind="outline" scopeKey="book" projectKey={session.projectPath} initialSeedContent="异步载入的核心大纲" />
    <QuickFinalizeCard />
  </>))
  expect((host.querySelector('textarea') as HTMLTextAreaElement).value).toBe('异步载入的核心大纲')
  expect(invoke).toHaveBeenCalledWith('db:creative-variant-save',
    expect.objectContaining({ kind: 'outline', scopeKey: 'book', slot: 1, content: '异步载入的核心大纲' }),
    session.projectPath, session)
})
