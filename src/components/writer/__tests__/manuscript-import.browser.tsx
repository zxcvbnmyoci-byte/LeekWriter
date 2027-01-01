import { act } from 'react'
import { createRoot } from 'react-dom/client'
import { expect, it, vi } from 'vitest'
import { page } from 'vitest/browser'
import type { ProjectData } from '../../../shared/ipc-channels'
import { setActiveProjectSessionContext } from '../../../shared/project-session-context'
import { useProjectStore } from '../../../stores/project-store'
import StageSpine from '../../stage/StageSpine'
import ImportTxtDialog from '../ImportTxtDialog'

vi.mock('/src/stores/navigation/navigation-intents.ts', async importOriginal => ({
  ...await importOriginal<typeof import('../../../stores/navigation/navigation-intents')>(),
  navigate: vi.fn(),
}))

it('从 TXT 预览到导言编辑均不占用第一章，后续章沿用原稿编号', async () => {
  const original = useProjectStore.getState()
  const session = { projectId: 'book', leaseId: 'lease', projectPath: '/books/test.leek' }
  const host = document.createElement('div')
  document.body.append(host)
  host.className = 'paper-ink'
  const root = createRoot(host)
  const invoke = vi.fn(async (channel: string, ...args: unknown[]) => {
    if (channel === 'db:can-import-text') return true
    if (channel === 'db:manual-chapters-create') return { success: true, firstChapter: 1, firstId: 1, firstTitle: '启程' }
    if (channel === 'db:book-extra-save' && args[0] === 'introduction') return { success: true }
    throw new Error(channel)
  })
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  vi.stubGlobal('leekWriterAPI', { invoke })
  setActiveProjectSessionContext(session)
  useProjectStore.setState({ currentProject: {
    id: session.projectId, path: session.projectPath, name: '试读', sessionLease: session.leaseId,
  } as ProjectData })
  try {
    await act(async () => root.render(<ImportTxtDialog open onClose={vi.fn()} />))
    await expect.element(page.getByRole('button', { name: '导入单个 TXT' })).toBeEnabled()
    const input = document.querySelector<HTMLInputElement>('input[type="file"]')!
    const files = new DataTransfer()
    files.items.add(new File(['简介\n第一章 启程\n甲\n第七章\n乙'], '试读.txt', { type: 'text/plain' }))
    await act(async () => {
      input.files = files.files
      input.dispatchEvent(new Event('change', { bubbles: true }))
    })
    await expect.element(page.getByText('导言（不占章号）')).toBeVisible()
    await act(async () => page.getByRole('button', { name: '导入 2 章' }).click())
    expect(invoke.mock.calls.find(([key]) => key === 'db:manual-chapters-create')?.[1]).toMatchObject({
      introduction: '简介', chapters: [{ chapterNumber: 1, content: '甲' }, { chapterNumber: 7, content: '乙' }],
    })
    await act(async () => root.render(<StageSpine stages={[]} location={null}
      chapters={[{ number: 1, title: '启程', draft: null, phase: 'todo', running: false, hasFinal: false }]}
      onStage={vi.fn()} onChapter={vi.fn()} onResource={vi.fn()} />))
    const open = () => act(async () => page.getByRole('button', { name: '导言' }).click())
    await open()
    const field = page.getByRole('textbox', { name: '导言' })
    await expect.element(field).toHaveValue('简介')
    await act(async () => field.fill('改后简介'))
    await act(async () => page.getByRole('button', { name: '保存', exact: true }).click())
    await open()
    await expect.element(field).toHaveValue('改后简介')
  } finally {
    await act(async () => root.unmount())
    host.remove()
    setActiveProjectSessionContext(null)
    useProjectStore.setState(original)
    vi.unstubAllGlobals()
  }
})
