/* eslint-disable react-refresh/only-export-components */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { StoreApi } from 'zustand'
import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'

import { useWriterAssistantStore } from '../../../../stores/writer-assistant-store'
import type { ProjectData } from '../../../../shared/ipc-channels'
import { setActiveProjectSessionContext } from '../../../../shared/project-session-context'
import { registerEditorExitSaveHandler, useEditorStore } from '../../../../stores/editor-store'
import { useLayoutStore } from '../../../../stores/layout-store'
import { useLLMStore } from '../../../../stores/llm-store'
import { useLocaleStore } from '../../../../stores/locale-store'
import { navigate } from '../../../../stores/navigation/navigation-intents'
import { useStageStore } from '../../../../stores/navigation/stage-store'
import { useProjectStore } from '../../../../stores/project-store'
import { useThemeStore } from '../../../../stores/theme-store'
import { useWorkflowStore } from '../../../../stores/workflow-store'
import { IS_MAC } from '../../shortcut-keys'
import { useStageShortcuts } from '../../use-stage-shortcuts'
import { useWriting } from '../../../../services/agent-writing'
import StageSettings from '../StageSettings'

const COMMAND = IS_MAC ? { metaKey: true } : { ctrlKey: true }

;(globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true

type Api = { invoke: (channel: string, ...args: unknown[]) => Promise<unknown>; on: () => () => void }
const win = window as unknown as { leekWriterAPI?: Api }

function snapshot<T>(store: StoreApi<T>): () => void {
  const state = store.getState()
  return () => store.setState(state, true)
}
const restores = [snapshot(useWriting), snapshot(useLocaleStore), snapshot(useWriterAssistantStore), snapshot(useLayoutStore), snapshot(useStageStore), snapshot(useLLMStore), snapshot(useThemeStore), snapshot(useProjectStore), snapshot(useEditorStore), snapshot(useWorkflowStore)]
const PAGE_LANG = document.documentElement.lang


let root: Root | undefined
let host: HTMLDivElement | undefined

/** 与 StageShell 同样接线：外壳的快捷键先于设置页注册，沉浸写作读 stage-store。 */
function Shortcuts({ library }: { library: boolean }) {
  useStageShortcuts({ library, focus: useStageStore(s => s.focus) })
  return null
}

async function mount(library = false) {
  host = document.createElement('div')
  host.className = 'paper-ink stage-shell'
  host.style.cssText = 'width: 1200px; height: 860px; display: flex;'
  document.body.append(host)
  root = createRoot(host)
  await act(async () => root!.render(<><Shortcuts library={library} /><StageSettings library={library} /></>))
}

const buttons = () => [...document.querySelectorAll<HTMLButtonElement>('button')]
const byName = (name: string) => buttons().find(button => (button.getAttribute('aria-label') ?? button.textContent?.trim()) === name)
const heading = () => host!.querySelector('h1')?.textContent

async function click(element: HTMLElement | undefined) {
  expect(element, '要点击的元素存在').toBeTruthy()
  await act(async () => element!.click())
}

async function key(name: string, target: EventTarget = window, init: KeyboardEventInit = {}) {
  await act(async () => { target.dispatchEvent(new KeyboardEvent('keydown', { key: name, bubbles: true, cancelable: true, ...init })) })
}
beforeEach(() => {
  win.leekWriterAPI = {
    invoke: async channel => channel === 'config:get' ? {} : channel === 'update:get-state' ? { status: 'disabled', currentVersion: '1.2.2', isReminderDeferred: false }
      : channel === 'cloud-backup:nutstore-accounts' ? { success: true, accounts: [] }
      : channel === 'llm:list-models' ? useLLMStore.getState().models : undefined,
    on: () => () => undefined,
  }
  useLayoutStore.setState({ settingsOpen: true, settingsSection: 'appearance' })
})

afterEach(async () => {
  await act(async () => root?.unmount())
  host?.remove()
  root = undefined
  host = undefined
  delete win.leekWriterAPI
  setActiveProjectSessionContext(null)
  for (const restore of restores) restore()
  document.documentElement.lang = PAGE_LANG
})

describe('设置页', () => {
  it('按常用、数据与关于两组排列，按参数打开对应分组', async () => {
    useLayoutStore.setState({ settingsSection: 'backup' })
    await mount()
    const groups = [...host!.querySelectorAll('nav [role="group"]')].map(group => ({
      group: group.getAttribute('aria-label'),
      pages: [...group.querySelectorAll('.stage-set-link-name')].map(name => name.textContent),
    }))
    expect(groups).toEqual([
      { group: '常用', pages: ['软件外观', 'Agent MCP'] },
      { group: '数据与关于', pages: ['项目备份', '关于'] },
    ])
    expect(heading()).toBe('项目备份')
    expect(host!.querySelector('[aria-current="page"]')?.textContent).toBe('项目备份')

    await click(byName('软件外观'))
    expect(heading()).toBe('软件外观')
    await click(byName('关于'))
    expect(useLayoutStore.getState().settingsSection).toBe('about')
    expect(heading()).toBe('关于')
  })

  it('复制结果居中显示两秒，重复点击时重新计时，失败时提示重试', async () => {
    const config = JSON.stringify({ mcpServers: { leekwriter: { command: 'C:\\Program Files\\LeekWriter\\leekwriter.exe', args: ['--mcp-stdio'], env: { LEEKWRITER_MCP_PORT: '43129' } } } })
    win.leekWriterAPI!.invoke = async channel => channel === 'leekwriter-mcp:config' ? config : { enabled: false, running: false }
    useLayoutStore.setState({ settingsSection: 'leekwriter-mcp' })
    await mount()
    const clipboard = vi.spyOn(navigator.clipboard, 'writeText').mockResolvedValue(undefined)
    const notice = () => document.querySelector<HTMLElement>('.stage-copy-notice')
    const advance = (ms: number) => act(async () => { vi.advanceTimersByTime(ms) })
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
    try {
      const button = byName('复制给 Agent')
      await click(button)
      expect(notice()?.textContent).toContain('连接配置和写作指南已复制')
      const rect = notice()!.getBoundingClientRect()
      expect(Math.abs(rect.left + rect.width / 2 - window.innerWidth / 2)).toBeLessThan(1)
      expect(Math.abs(rect.top + rect.height / 2 - window.innerHeight / 2)).toBeLessThan(1)
      await advance(1000)
      await click(button)
      await advance(1999)
      expect(document.querySelectorAll('.stage-copy-notice')).toHaveLength(1)
      await advance(1)
      expect(notice()).toBeNull()
      clipboard.mockRejectedValueOnce(new Error('denied'))
      await click(button)
      expect(notice()?.getAttribute('role')).toBe('alert')
      expect(notice()?.textContent).toContain('复制失败')
      await advance(2000)
      expect(notice()).toBeNull()
    } finally {
      vi.useRealTimers()
      clipboard.mockRestore()
    }
  })

  it('拒绝损坏的连接配置，复制时排除其他服务和凭据', async () => {
    const server = { command: '/Applications/LeekWriter', args: ['--mcp-stdio'], env: { LEEKWRITER_MCP_PORT: '43129', SECRET: 'private' } }
    let config = ''
    win.leekWriterAPI!.invoke = async channel => channel === 'leekwriter-mcp:config' ? config : { enabled: false, running: false }
    useLayoutStore.setState({ settingsSection: 'leekwriter-mcp' })
    await mount()
    const clipboard = vi.spyOn(navigator.clipboard, 'writeText').mockResolvedValue(undefined)
    try {
      const button = byName('复制给 Agent')
      for (const change of [{ command: 'leekwriter' }, { args: [] }, { env: { LEEKWRITER_MCP_PORT: '65536' } }]) {
        config = JSON.stringify({ mcpServers: { leekwriter: { ...server, ...change } } })
        await click(button)
        expect(document.querySelector('.stage-copy-notice[role="alert"]')).toBeTruthy()
        expect(clipboard).not.toHaveBeenCalled()
      }
      config = JSON.stringify({ mcpServers: { leekwriter: server, unrelated: {} } })
      await click(button)
      expect(clipboard).toHaveBeenCalledTimes(1)
      expect(clipboard.mock.calls[0][0]).not.toMatch(/unrelated|private|SECRET/u)
    } finally {
      clipboard.mockRestore()
    }
  })

  it('复制本机连接位置和交接规则，只显示一个复制按钮', async () => {
    const config = JSON.stringify({ mcpServers: { leekwriter: { command: '/Applications/LeekWriter.app/Contents/MacOS/leekwriter', args: ['--mcp-stdio'], env: { LEEKWRITER_MCP_PORT: '45678' } } } })
    win.leekWriterAPI!.invoke = async channel => channel === 'leekwriter-mcp:config' ? config : { enabled: false, running: false }
    useLayoutStore.setState({ settingsSection: 'leekwriter-mcp' })
    await mount()
    const clipboard = vi.spyOn(navigator.clipboard, 'writeText').mockResolvedValue(undefined)
    try {
      await click(byName('复制给 Agent'))
      expect(document.querySelectorAll('.stage-copy-notice[role="status"]')).toHaveLength(1)
      const guide = clipboard.mock.calls[0][0]
      expect(guide).not.toContain('http://127.0.0.1')
      expect(guide.indexOf('```json')).toBeLessThan(guide.indexOf('从零开书'))
      for (const term of ['只收到这份指南', '无需先打开作品', 'leekwriter_read_project', 'leekwriter_begin_writing', 'leekwriter_pause_writing', 'leekwriter_finish_writing', 'draftRevision']) expect(guide).toContain(term)
      for (const term of [
        '作品设定', '大纲构架', '人物关系', '伏笔安排', '剧情树', '本地资料库',
        'leekwriter_read_writing_context', 'leekwriter_read_creative_variants', 'leekwriter_read_characters',
        'leekwriter_read_plot', 'leekwriter_confirm_thread_event', 'currentState.updatedAtChapter',
        '优先用 MCP', 'Computer Use', '直接写入可编辑的章节正文', '不占用编号正文草稿',
        'leekwriter_list_books', 'leekwriter_open_book', 'projectId', 'sessionKey', 'PROJECT_SESSION_MISMATCH',
        'expectedBlueprintRevision', 'expectedMetadataRevision', 'METADATA_REVISION_CONFLICT', 'idleMinutes', 'AUTHOR_STOPPED',
        '许愿模式', 'leekwriter_create_book', 'draftsOnly', 'allowFinalize', '1–6', 'leekwriter_finalize', 'expectedFinalRevision', 'finalizationAccess', 'workingDraft',
        'finalizedHistory', 'workingHistory', 'nextChapterNumber', 'includeIntroduction', 'assignment', 'laterStateOmitted', 'expectedRevision', 'leekwriter_set_mode', 'allowReplace',
      ]) expect(guide).toContain(term)
      expect(guide).not.toMatch(/勾选「也允许替换|全托管模式|没有定稿工具|stateEffectiveChapter|new-version|需要 Node\.js/u)
      expect(JSON.parse(guide.split('```json\n')[1].split('\n```')[0])).toEqual(JSON.parse(config))
      expect(byName('复制配置')).toBeUndefined()
    } finally {
      clipboard.mockRestore()
    }
  })

  it.each(['zh-TW', 'en-US'] as const)('复制 %s 指南时保留本机路径原文', async locale => {
    const config = JSON.stringify({ mcpServers: { leekwriter: { command: '/用户/软件/写作 $&/LeekWriter', args: ['--mcp-stdio'], env: { LEEKWRITER_MCP_PORT: '43129' } } } })
    win.leekWriterAPI!.invoke = async channel => channel === 'leekwriter-mcp:config' ? config : { enabled: false, running: false }
    useLocaleStore.setState({ interfaceLocale: locale, locale: locale === 'en-US' ? 'en-US' : 'zh-CN' })
    useLayoutStore.setState({ settingsSection: 'leekwriter-mcp' })
    await mount()
    const clipboard = vi.spyOn(navigator.clipboard, 'writeText').mockResolvedValue(undefined)
    try {
      await click(byName(useLocaleStore.getState().text('复制给 Agent', 'Copy for Agent')))
      expect(document.querySelectorAll('.stage-copy-notice[role="status"]')).toHaveLength(1)
      const guide = clipboard.mock.calls[0][0]
      expect(JSON.parse(guide.split('```json\n')[1].split('\n```')[0])).toEqual(JSON.parse(config))
      expect(guide).not.toContain('MCP_CONFIG')
      expect(guide).toContain('leekwriter_read_writing_context')
      expect(guide).toContain('leekwriter_finalize')
      expect(guide).not.toContain('cannot finalize a manuscript')
      expect(guide).toContain(locale === 'en-US' ? 'writing partner' : 'LeekWriter 寫作')
    } finally {
      clipboard.mockRestore()
    }
  })

  it('项目备份先显示本地存档，再显示坚果云，打开时只读取配置', async () => {
    const invoke = vi.fn(async (channel: string) => channel === 'cloud-backup:nutstore-accounts'
      ? { success: true, accounts: [] } : { success: true, binding: null, account: null })
    win.leekWriterAPI!.invoke = invoke
    useLayoutStore.setState({ settingsSection: 'backup' })
    const book = { id: 'book', path: '/books/test.leek', name: '灯塔', sessionLease: 'lease' } as ProjectData
    useProjectStore.setState({ currentProject: book })
    await mount()
    expect(byName('导出本地存档')).toBeTruthy()
    expect(byName('从本地存档恢复副本')).toBeTruthy()
    expect(host!.textContent).not.toContain('WebDAV')
    expect(byName('坚果云同步')).toBeUndefined()
    expect([...host!.querySelectorAll('section h3')].map(h => h.textContent)).toEqual(['本地便携存档', '坚果云'])
    expect(byName('连接并绑定')).toBeTruthy()
    expect(byName('同步到坚果云')).toBeTruthy()
    expect(invoke.mock.calls.map(([channel]) => channel).sort()).toEqual(['cloud-backup:nutstore-accounts', 'cloud-backup:view'])
  })

  it('坚果云快捷入口定位到项目备份下方，书房中也可恢复本地副本和连接坚果云', async () => {
    const scroll = vi.spyOn(Element.prototype, 'scrollIntoView')
    try {
      useLayoutStore.setState({ settingsSection: 'nutstore' })
      useProjectStore.setState({ currentProject: null })
      await mount(true)
      expect(heading()).toBe('项目备份')
      expect(byName('项目备份')?.getAttribute('aria-current')).toBe('page')
      expect(byName('从本地存档恢复副本')).toBeTruthy()
      expect(byName('连接坚果云')).toBeTruthy()
      const email = host!.querySelector('#backup-username')
      expect(email).toBeTruthy()
      expect(scroll.mock.contexts).toContain(email!.closest('[data-nutstore-section]'))
      await click(byName('项目备份'))
      expect(useLayoutStore.getState().settingsSection).toBe('backup')
      expect(host!.querySelector('#backup-username')).toBe(email)
    } finally {
      scroll.mockRestore()
    }
  })

  it('切换 MCP 服务并显示作品锁定说明', async () => {
    const invoke = vi.fn(async (channel: string, enabled?: unknown) => {
      if (channel === 'leekwriter-mcp:activity') return [{ at: Date.now(), book: '雾港', action: 'leekwriter_save_draft', chapter: 6, delta: 128 }]
      if (channel === 'leekwriter-mcp:get-state') return { enabled: false, running: false }
      if (channel === 'leekwriter-mcp:set-enabled') return { enabled, running: enabled }
    })
    win.leekWriterAPI!.invoke = invoke
    useLayoutStore.setState({ settingsSection: 'leekwriter-mcp' })
    await mount()
    expect(heading()).toBe('Agent MCP')
    expect(host!.querySelectorAll('[role="switch"]')).toHaveLength(1)
    expect(host!.textContent).not.toMatch(/Node\.js|一部作品，一次交接|也允许替换已有定稿/u)
    expect(host!.querySelector('.stage-mcp-heading')?.textContent).toContain('启用 MCP先启用 MCP')
    expect(host!.querySelector('.stage-mcp-instructions')?.textContent).toBe('点击「复制给 Agent」，把复制的文本（连接配置和写作指南）发给你的 Agent。可在对话中选择讨论、协作或许愿模式来创作你的作品。')
    expect(host!.querySelector('.stage-mcp-lock')?.textContent).toBe('书架上的「AI 正在写作」提醒你暂时别改这本书。点「停止并解锁」，AI 就不能继续写入这本书。其他作品不受影响。')
    expect(host!.textContent).toContain('雾港 · 第 6 章')
    expect(host!.textContent).toContain('保存正文 · +128 字')
    expect(byName('复制给 Agent')).toBeTruthy()
    await click(host!.querySelector<HTMLElement>('[role="switch"]')!)
    expect(invoke).toHaveBeenCalledWith('leekwriter-mcp:set-enabled', true)
    expect(host!.textContent).toContain('已启用')
  })

  it('设置页开着时 Ctrl S 不保存藏在后面的标签', async () => {
    const save = vi.fn(async () => undefined)
    const off = registerEditorExitSaveHandler({ tabId: 'config-tab', type: 'config', save })
    try {
      useEditorStore.setState({ tabs: [{ id: 'config-tab', name: '设定', type: 'config', dirty: true }], activeTabId: 'config-tab' })
      await mount()
      await key('s', window, COMMAND)
      expect(save).not.toHaveBeenCalled()
    } finally {
      off()
    }
  })

  it('缩放在外观里：放大、缩小、还原', async () => {
    const zoomIn = vi.fn()
    const zoomOut = vi.fn()
    const zoomReset = vi.fn()
    useThemeStore.setState({ zoom: 1.1, zoomIn, zoomOut, zoomReset })
    useLayoutStore.setState({ settingsSection: 'appearance' })
    await mount()
    const group = host!.querySelector('[role="group"][aria-label="界面缩放"]')!
    expect(group.querySelector('output')?.textContent).toBe('110%')
    await click(byName('放大'))
    await click(byName('缩小'))
    await click(byName('还原'))
    expect([zoomIn.mock.calls.length, zoomOut.mock.calls.length, zoomReset.mock.calls.length]).toEqual([1, 1, 1])
  })

  it('界面语言选「日本語」：立即保存并生效，未翻译的内联文案显示英文；切回中文恢复 (#722)', async () => {
    const saved: unknown[] = []
    const invoke = win.leekWriterAPI!.invoke
    win.leekWriterAPI!.invoke = async (channel, ...args) => {
      if (channel !== 'config:set') return invoke(channel, ...args)
      saved.push(args[0])
      return { success: true }
    }
    useLocaleStore.setState({ interfaceLocale: 'zh-CN', locale: 'zh-CN' })
    useLayoutStore.setState({ settingsSection: 'appearance' })
    await mount()
    const select = () => host!.querySelector<HTMLSelectElement>('select.stage-select')!
    const choose = async (value: string) => act(async () => {
      Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value')!.set!.call(select(), value)
      select().dispatchEvent(new Event('change', { bubbles: true }))
    })
    expect(select().querySelector('option[value="ja-JP"]')?.textContent).toBe('日本語')

    await choose('ja-JP')
    expect(saved).toEqual([{ locale: 'ja-JP' }])
    expect(document.documentElement.lang).toBe('ja-JP')
    expect(select().value).toBe('ja-JP')
    expect(host!.textContent).toContain('Interface language')
    expect(useLocaleStore.getState().t('error.projectNotOpen')).toBe('先にプロジェクトを開いてください。')

    await choose('zh-CN')
    expect(saved).toEqual([{ locale: 'ja-JP' }, { locale: 'zh-CN' }])
    expect(select().value).toBe('zh-CN')
    expect(host!.textContent).toContain('界面语言')
  })

  it('主题单选组只占一个 Tab 停靠点，方向键换主题并移动焦点，带修饰键时不动', async () => {
    const setTheme = vi.fn((theme: string) => useWriterAssistantStore.setState({ writingTheme: theme } as never))
    useWriterAssistantStore.setState({ writingTheme: 'light', setWritingTheme: setTheme } as never)
    useLayoutStore.setState({ settingsSection: 'appearance' })
    await mount()
    const radios = () => [...host!.querySelectorAll<HTMLButtonElement>('[role="radiogroup"][aria-label="主题"] [role="radio"]')]
    expect(radios().map(radio => [radio.textContent, radio.getAttribute('aria-checked'), radio.tabIndex]))
      .toEqual([['默认白纯净白纸', 'true', 0], ['护眼绿豆沙护眼', 'false', -1], ['羊皮纸暖黄纸张', 'false', -1], ['夜间黑深夜码字', 'false', -1]])

    radios()[0].focus()
    await key('ArrowRight', radios()[0], { altKey: true })
    expect(setTheme).not.toHaveBeenCalled()
    await key('ArrowRight', radios()[0])
    expect(setTheme).toHaveBeenCalledWith('green')
    expect(document.activeElement).toBe(radios()[1])
    expect(radios().map(radio => radio.tabIndex)).toEqual([-1, 0, -1, -1])
  })

  it('返回或 Esc 关闭设置页；书房里写「返回书房」', async () => {
    await mount(true)
    expect(byName('返回书房')).toBeTruthy()
    await key('Escape')
    expect(useLayoutStore.getState().settingsOpen).toBe(false)

    await act(async () => useLayoutStore.setState({ settingsOpen: true }))
    await click(byName('返回书房'))
    expect(useLayoutStore.getState().settingsOpen).toBe(false)
  })

  it('沉浸写作里打开设置页：Esc 收起设置页，仍在沉浸写作；再按 Esc 才退出沉浸', async () => {
    useStageStore.setState({ focus: true })
    await mount()
    await key('Escape')
    expect([useLayoutStore.getState().settingsOpen, useStageStore.getState().focus]).toEqual([false, true])
    await key('Escape')
    expect(useStageStore.getState().focus).toBe(false)
  })

  it('打开作品途中的默认落点不收起设置页；去具体的阶段才收起', async () => {
    setActiveProjectSessionContext({ projectId: 'p', leaseId: 'l', projectPath: 'C:\\novels\\p' })
    useProjectStore.setState({ currentProject: { id: 'p', sessionLease: 'l', name: '灯塔', path: 'C:\\novels\\p', novelConfig: {} } as unknown as ProjectData })
    useEditorStore.setState({ tabs: [], activeTabId: null })
    navigate({ kind: 'settings', section: 'appearance' })
    navigate({ kind: 'stage' })
    expect(useLayoutStore.getState().settingsOpen).toBe(true)
    navigate({ kind: 'stage', stage: 'setup' })
    expect(useLayoutStore.getState().settingsOpen).toBe(false)
  })

})
