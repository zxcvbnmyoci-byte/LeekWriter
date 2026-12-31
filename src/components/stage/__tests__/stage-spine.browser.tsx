import { afterEach, describe, expect, it, vi } from 'vitest'
import { page, userEvent } from 'vitest/browser'
import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'

import '../../../index.css'
import '../stage.css'
import '../../../styles/paper-ink/index.css'
import type { DraftMeta } from '../../../services/draft-index'
import {
  deriveChapters, deriveStages, focusChapter, landingStage, type WorkFacts,
} from '../../../stores/navigation/stage-progress'
import { useLocaleStore } from '../../../stores/locale-store'
import StageSpine from '../StageSpine'

;(globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true

let root: Root | undefined
let host: HTMLDivElement | undefined

afterEach(async () => {
  await act(async () => root?.unmount())
  host?.remove()
  root = undefined
  host = undefined
})

/** 时间取数据库 datetime('now') 的写法；不给时按版本号排在同一天里。 */
const draft = (chapterNumber: number, version: number, status: DraftMeta['status'], createdAt = `2026-10-12 0${version}:00:00`, updatedAt = createdAt): DraftMeta => ({
  id: chapterNumber * 10 + version, chapterNumber, version, status, createdAt, updatedAt, source: 'write',
  filePath: `ai-novel://draft/${chapterNumber * 10 + version}`, fileName: `draft_v${version}.md`,
})

const READY_CONFIG: WorkFacts['config'] = { coreOutline: '雾钟每晚提前一刻响起。', genre: '悬疑', targetAudience: '成年读者', totalChapters: 12, wordsPerChapter: 3000 }
const ALL_ARCHITECTURE = { premise: true, characters: true, worldbuilding: true, synopsis: true }
const blueprints = (count: number) => Array.from({ length: count }, (_, index) => ({ chapterNumber: index + 1, title: `第${index + 1}章标题` }))

function facts(overrides: Partial<WorkFacts> = {}): WorkFacts {
  return { config: READY_CONFIG, architecture: ALL_ARCHITECTURE, blueprints: blueprints(12), drafts: {}, runningChapters: new Set(), ...overrides }
}

/** 写作中的作品：1、2 章定稿，3 章已审稿（草稿上有一份审稿，还有一份旧草稿归档），4 章已修稿，5 章草稿，6 章正在生成。 */
const WRITING = facts({
  drafts: {
    1: [draft(1, 1, 'finalized')],
    2: [draft(2, 2, 'finalized'), draft(2, 1, 'archived')],
    3: [draft(3, 2, 'draft'), draft(3, 1, 'archived')],
    4: [draft(4, 1, 'revised')],
    5: [draft(5, 1, 'draft')],
  },
  chapterFacts: { 32: { mergeable: [], stale: [], latestReview: { createdAt: '2026-10-12 03:00:00', cycleStatus: 'not-generated' }, lastMergedAt: null } },
  runningChapters: new Set([6]),
})

describe('四个阶段的状态由项目数据派生', () => {
  it('新作品：设定进行中并写明还差哪几项，其余三步未开始', () => {
    const stages = deriveStages(facts({
      config: { coreOutline: '', genre: '悬疑', targetAudience: '', totalChapters: 24, wordsPerChapter: 3000 },
      architecture: {}, blueprints: [],
    }))
    expect(stages.map(status => status.stage)).toEqual(['setup', 'architecture', 'blueprint', 'manuscript'])
    expect(stages[0]).toEqual({ stage: 'setup', missing: ['coreOutline', 'targetAudience'], progress: { state: 'active', ratio: 0.5 } })
    expect(stages.slice(1).map(status => status.progress)).toEqual([{ state: 'todo' }, { state: 'todo' }, { state: 'todo' }])
    expect(landingStage(stages)).toBe('setup')
  })

  it('篇幅缺章数或每章字数也算设定未齐', () => {
    const [setup] = deriveStages(facts({ config: { ...READY_CONFIG, wordsPerChapter: 0 } }))
    expect(setup).toMatchObject({ missing: ['length'], progress: { state: 'active', ratio: 0.75 } })
  })

  it('架构按已有内容的节数计进度；蓝图按 ia.md 至少 1 章即完成', () => {
    const stages = deriveStages(facts({ architecture: { premise: true, characters: true }, blueprints: blueprints(3) }))
    expect(stages[0].progress).toEqual({ state: 'done' })
    expect(stages[1]).toMatchObject({ filled: 2, total: 4, progress: { state: 'active', ratio: 0.5 } })
    expect(stages[2]).toMatchObject({ planned: 3, total: 12, progress: { state: 'done' } })
    expect(stages[3].progress).toEqual({ state: 'todo' })
    // 用户决定 B（#394 §6）：已有蓝图时架构没写完不拉回架构，落点跳到下一个未完成的阶段。
    expect(landingStage(stages)).toBe('manuscript')
    expect(landingStage(deriveStages(facts({ architecture: { premise: true, characters: true }, blueprints: [] })))).toBe('architecture')
    // 已有正文就落在写作位置：没有蓝图（大纲没写完或已写完）也不落到空的蓝图页。
    const written = { blueprints: [], drafts: { 1: [draft(1, 1, 'finalized')] } }
    expect(landingStage(deriveStages(facts({ ...written, architecture: { premise: true, characters: true } })))).toBe('manuscript')
    expect(landingStage(deriveStages(facts(written)))).toBe('manuscript')
    expect(deriveStages(facts({ blueprints: [] }))[2].progress).toEqual({ state: 'todo' })
  })

  it('分批规划的作品（100 章规划了 20 章）写到第 5 章时，蓝图已完成，落点是正文', () => {
    const partial = facts({ config: { ...READY_CONFIG, totalChapters: 100 }, blueprints: blueprints(20),
      drafts: { 1: [draft(1, 1, 'finalized')], 5: [draft(5, 1, 'draft')] } })
    const stages = deriveStages(partial)
    expect(stages[2]).toMatchObject({ planned: 20, total: 100, progress: { state: 'done' } })
    expect(stages[3]).toMatchObject({ finalized: 1, total: 100, progress: { state: 'active', ratio: 0.01 } })
    expect(landingStage(stages)).toBe('manuscript')
    expect(focusChapter(deriveChapters(partial))?.number).toBe(5)
  })

  it('定稿之后又有更新的未归档草稿（版本历史回退）：按草稿显示、打开这份草稿、不计入定稿；定稿之前的旧草稿不影响', () => {
    const reverted = facts({ drafts: {
      1: [draft(1, 3, 'draft'), draft(1, 2, 'finalized'), draft(1, 1, 'draft')],
      2: [draft(2, 2, 'finalized'), draft(2, 1, 'reviewed')],
    } })
    const rows = deriveChapters(reverted)
    expect([rows[0].phase, rows[0].draft?.version, rows[1].phase, rows[1].draft?.version]).toEqual(['draft', 3, 'final', 2])
    expect(deriveStages(reverted)[3]).toMatchObject({ finalized: 1 })
    expect(focusChapter(rows)?.number).toBe(1)
  })

  it('三稿里给较旧的第 2 稿定稿：定稿前就有的第 3 稿不算定稿后的草稿，整章仍是定稿；定稿后才建的稿才算', () => {
    const olderFinalized = facts({ drafts: {
      1: [draft(1, 3, 'draft', '2026-10-12 03:00:00'), draft(1, 2, 'finalized', '2026-10-12 02:00:00', '2026-10-12 05:00:00'), draft(1, 1, 'draft')],
      2: [draft(2, 4, 'draft', '2026-10-12 06:00:00'), draft(2, 3, 'reviewed', '2026-10-12 03:00:00'), draft(2, 2, 'finalized', '2026-10-12 02:00:00', '2026-10-12 05:00:00')],
    } })
    const rows = deriveChapters(olderFinalized)
    expect([rows[0].phase, rows[0].draft?.version, rows[1].phase, rows[1].draft?.version]).toEqual(['final', 2, 'draft', 4])
    expect(deriveStages(olderFinalized)[3]).toMatchObject({ finalized: 1 })
  })

  it('开始写作后正文按定稿比例进行中；全部定稿后四步都完成', () => {
    const writing = deriveStages(WRITING)
    expect(writing.map(status => status.progress.state)).toEqual(['done', 'done', 'done', 'active'])
    expect(writing[3]).toMatchObject({ finalized: 2, total: 12, progress: { ratio: 2 / 12 } })
    expect(landingStage(writing)).toBe('manuscript')

    const done = deriveStages(facts({ drafts: Object.fromEntries(blueprints(12).map(({ chapterNumber }) => [chapterNumber, [draft(chapterNumber, 1, 'finalized')]])) }))
    expect(done.map(status => status.progress.state)).toEqual(['done', 'done', 'done', 'done'])
  })

  it('章节状态来自草稿与定稿：定稿优先，其余取最新的未归档稿，正在生成的章另外标出', () => {
    const rows = deriveChapters(WRITING)
    expect(rows.slice(0, 7).map(row => [row.number, row.phase, row.running])).toEqual([
      [1, 'final', false], [2, 'final', false], [3, 'reviewed', false], [4, 'revised', false], [5, 'draft', false], [6, 'todo', true], [7, 'todo', false],
    ])
    expect(rows[2].draft?.version).toBe(2)
    expect(rows[1].draft?.status).toBe('finalized')
    // 用户决定（#407 第 2 轮）：几章都在写时落在最后一章在写的。
    expect(focusChapter(rows)?.number).toBe(5)
  })
})

describe('流程脊', () => {
  async function mount(location: Parameters<typeof StageSpine>[0]['location'], spy = vi.fn()) {
    host = document.createElement('div')
    host.className = 'paper-ink stage-shell'
    host.style.cssText = 'height: 860px; width: 1280px; display: flex;'
    document.body.append(host)
    root = createRoot(host)
    await act(async () => root!.render(
      <StageSpine
        stages={deriveStages(WRITING)}
        chapters={deriveChapters(WRITING)}
        location={location}
        onStage={stage => spy('stage', stage)}
        onChapter={chapter => spy('chapter', chapter)}
        onResource={page => spy('resource', page)}
        onSettings={() => spy('settings')}
      />,
    ))
    return host
  }

  it('蓝图创作说明靠近侧栏底部，较矮窗口能滚动读到末尾', async () => {
    const shell = await mount({ kind: 'stage', stage: 'setup' })
    shell.style.flexDirection = 'row'
    shell.style.height = '800px'
    await act(async () => page.getByRole('tab', { name: '蓝图大纲' }).click())
    const panel = shell.querySelector<HTMLElement>('.wa-outline-panel')!
    const guide = panel.querySelector<HTMLElement>('.wa-outline-guide')!
    const links = panel.querySelector<HTMLElement>('.stage-resources')!
    shell.lang = 'zh-CN'
    expect(parseFloat(getComputedStyle(guide).fontSize)).toBeGreaterThanOrEqual(14)
    // 首行用足说明框宽度，末行保留自然长度。
    for (const paragraph of guide.querySelectorAll('p')) {
      const range = document.createRange()
      range.selectNodeContents(paragraph)
      const rects = [...range.getClientRects()]
      const firstLineEnd = Math.max(...rects.filter(r => r.top < rects[0].bottom).map(r => r.right))
      expect(guide.getBoundingClientRect().right - firstLineEnd).toBeLessThan(15)
    }
    expect(guide.getBoundingClientRect().top - links.getBoundingClientRect().bottom).toBeGreaterThanOrEqual(24)
    expect(Math.abs(guide.getBoundingClientRect().bottom - panel.getBoundingClientRect().bottom)).toBeLessThan(1)
    shell.style.height = '540px'
    expect(panel.scrollHeight).toBeGreaterThan(panel.clientHeight)
    panel.scrollTop = panel.scrollHeight
    expect(Math.abs(guide.getBoundingClientRect().bottom - panel.getBoundingClientRect().bottom)).toBeLessThan(1)
    expect(panel.scrollWidth).toBe(panel.clientWidth)
  })

  it('切换蓝图大纲时合并展示大纲与辅助资料，作品设定在大纲构架之上，无重复按钮且不含版本历史', async () => {
    await mount({ kind: 'stage', stage: 'architecture' })
    await act(async () => page.getByRole('tab', { name: '蓝图大纲' }).click())
    const rows = host!.querySelectorAll('.stage-resources button')
    expect([...rows].map(row => row.textContent)).toEqual(['作品设定', '大纲构架', '人物关系', '伏笔安排', '剧情树', '本地资料库'])
    expect([...rows].map(row => row.getAttribute('aria-current'))).toEqual([null, 'page', null, null, null, null])
    expect(host!.textContent).not.toContain('版本历史')
  })

  it('目录显示当前章节、写作状态和正在生成的章节', async () => {
    await mount({ kind: 'stage', stage: 'manuscript', chapter: 3 })
    const rows = host!.querySelectorAll('.wa-chapter-item')
    expect(rows).toHaveLength(12)
    expect([...rows].slice(0, 6).map(row => row.querySelector('.wa-chapter-badge')?.textContent))
      .toEqual(['定稿', '定稿', '待修稿', '待定稿', '待审稿', '生成中'])
    expect([...rows].filter(row => row.getAttribute('aria-current') === 'page')).toEqual([rows[2]])
  })

  it('没有章名的章用「第 N 章」', async () => {
    host = document.createElement('div')
    host.className = 'paper-ink stage-shell'
    document.body.append(host)
    root = createRoot(host)
    const unplanned = facts({ config: { ...READY_CONFIG, totalChapters: 0 }, blueprints: [], drafts: { 1: [draft(1, 1, 'finalized')], 2: [draft(2, 1, 'draft')] } })
    await act(async () => root!.render(
      <StageSpine stages={deriveStages(unplanned)} chapters={deriveChapters(unplanned)} location={{ kind: 'stage', stage: 'manuscript', chapter: 2 }}
        onStage={() => undefined} onChapter={() => undefined} onResource={() => undefined} onSettings={() => undefined} />,
    ))
    expect([...host.querySelectorAll('.wa-chapter-title')].map(node => node.textContent)).toEqual(['第 1 章', '第 2 章'])
  })

  it('回收站非空时有「回收站（N）」入口，点它打开回收站；不在正文阶段也有，空的时候没有（#564、#592）', async () => {
    const renderWith = async (trashCount: number, stage: 'manuscript' | 'blueprint', onTrash: () => void) => {
      await act(async () => root?.unmount())
      host?.remove()
      host = document.createElement('div')
      host.className = 'paper-ink stage-shell'
      document.body.append(host)
      root = createRoot(host)
      await act(async () => root!.render(
        <StageSpine stages={deriveStages(WRITING)} chapters={deriveChapters(WRITING)} location={{ kind: 'stage', stage }}
          onStage={() => undefined} onChapter={() => undefined} onResource={() => undefined} onSettings={() => undefined}
          trashCount={trashCount} onTrash={onTrash} />,
      ))
      if (stage === 'blueprint') await act(async () => page.getByRole('tab', { name: '章节细纲' }).click())
      return [...host.querySelectorAll<HTMLButtonElement>('button')].find(button => button.textContent?.startsWith('回收站'))
    }
    const onTrash = vi.fn()
    const entry = await renderWith(2, 'manuscript', onTrash)
    expect(entry?.textContent).toBe('回收站（2）')
    expect(entry?.closest('[aria-label="章节目录"]')).toBeNull()
    expect(entry?.getAttribute('aria-haspopup'), '读屏软件要知道点它会开对话框').toBe('dialog')
    await act(async () => entry!.click())
    expect(onTrash).toHaveBeenCalledOnce()

    expect(await renderWith(0, 'manuscript', onTrash)).toBeUndefined()
    expect((await renderWith(2, 'blueprint', onTrash))?.textContent, '正文阶段打不开时回收站是唯一的入口').toBe('回收站（2）')
  })

  it('默认打开章节目录，可以用键盘聚焦标签并搜索章节', async () => {
    await mount({ kind: 'stage', stage: 'blueprint' })
    await userEvent.tab()
    expect(document.activeElement?.textContent).toBe('章节正文')
    await act(async () => page.getByRole('searchbox').fill('第12章'))
    expect([...host!.querySelectorAll('.wa-chapter-title')].map(row => row.textContent)).toEqual(['第12章标题'])
  })

  it('章节列表晚于当前章渲染时，当前章也滚进列表可视区', async () => {
    const many = facts({ config: { ...READY_CONFIG, totalChapters: 80 }, blueprints: blueprints(80) })
    const props = { stages: deriveStages(many), location: { kind: 'stage', stage: 'manuscript', chapter: 70 } as const,
      onStage: () => undefined, onChapter: () => undefined, onResource: () => undefined, onSettings: () => undefined }
    host = document.createElement('div')
    host.className = 'paper-ink stage-shell'
    host.style.cssText = 'height: 640px; width: 1280px; display: flex;'
    document.body.append(host)
    root = createRoot(host)
    await act(async () => root!.render(<div className="stage-frame"><StageSpine {...props} chapters={[]} /></div>))
    await act(async () => root!.render(<div className="stage-frame"><StageSpine {...props} chapters={deriveChapters(many)} /></div>))
    const list = host.querySelector<HTMLElement>('[aria-label="章节目录"]')!
    const current = list.querySelector<HTMLElement>('[aria-current="page"]')!
    expect(current.textContent).toContain('第70章标题')
    const box = list.getBoundingClientRect()
    const rect = current.getBoundingClientRect()
    expect(list.scrollTop).toBeGreaterThan(0)
    expect(rect.top >= box.top - 1 && rect.bottom <= box.bottom + 1).toBe(true)
  })

  it('英文界面里只规划了一章时写 1 chapter，不写 1 chapters', async () => {
    useLocaleStore.setState({ locale: 'en-US' })
    try {
      host = document.createElement('div')
      host.className = 'paper-ink stage-shell'
      document.body.append(host)
      root = createRoot(host)
      const meta = async (total: number) => {
        const one = facts({ config: { ...READY_CONFIG, totalChapters: total }, blueprints: blueprints(1) })
        await act(async () => root!.render(<StageSpine stages={deriveStages(one)} chapters={deriveChapters(one)} location={null}
          onStage={() => undefined} onChapter={() => undefined} onResource={() => undefined} onSettings={() => undefined} />))
        return host!.querySelector('input')?.placeholder
      }
      expect(await meta(1)).toBe('Search 1 chapter…')
      expect(await meta(0)).toBe('Search 1 chapter…')
    } finally {
      useLocaleStore.setState({ locale: 'zh-CN' })
    }
  })

  it('点击章节细纲、章节与蓝图大纲时，回调收到对应的去处', async () => {
    const spy = vi.fn()
    const container = await mount({ kind: 'stage', stage: 'manuscript', chapter: 3 }, spy)
    await act(async () => page.getByRole('tab', { name: '章节细纲' }).click())
    await act(async () => page.getByRole('tab', { name: '章节正文', exact: true }).click())
    await act(async () => container.querySelectorAll<HTMLButtonElement>('[aria-label="章节目录"] .wa-chapter-item')[3].click())
    await act(async () => page.getByRole('tab', { name: '蓝图大纲' }).click())
    await act(async () => page.getByRole('button', { name: '本地资料库' }).click())
    expect(spy.mock.calls).toEqual([['stage', 'blueprint'], ['chapter', 4], ['resource', 'knowledge']])
  })
})
