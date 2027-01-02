import { act } from 'react'
import { createRoot } from 'react-dom/client'
import { expect, it, vi } from 'vitest'
import '../../../index.css'
import '../stage.css'
import StageTopBar from '../StageTopBar'
import { useStageStore } from '../../../stores/navigation/stage-store'

;(globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true

it.each([
  { library: true, focus: false, crumbs: [] },
  { library: false, focus: false, crumbs: ['设置', '软件外观'] },
  { library: false, focus: true, crumbs: [] },
])('顶栏空白区域允许拖动，按钮保留点击操作 $library / $focus', async props => {
  const host = document.createElement('div')
  host.style.width = '1360px'
  document.body.append(host)
  const root = createRoot(host)
  const toggleFocus = vi.fn()
  const palette = useStageStore.getState().palette
  try {
    await act(async () => root.render(<StageTopBar {...props} focusTitle={{ chapter: 1, title: '第一章' }}
      workMenu={[]} onToggleFocus={toggleFocus} />))
    const spacer = host.querySelector<HTMLElement>(props.focus ? '.stage-topbar-gap' : '.stage-topbar-center')!
    expect(spacer.offsetWidth).toBeGreaterThan(0)
    // Tauri ignores presses on descendants of a bare drag region.
    expect(spacer.closest('[data-tauri-drag-region]')?.getAttribute('data-tauri-drag-region')).toBe('deep')
    expect(host.querySelector('button[data-tauri-drag-region], button [data-tauri-drag-region]')).toBeNull()
    if (props.focus) {
      await act(async () => host.querySelector('button')!.click())
      expect(toggleFocus).toHaveBeenCalledOnce()
    } else {
      await act(async () => host.querySelector<HTMLElement>('.stage-search-hint')!.click())
      expect(useStageStore.getState().palette).toBe('commands')
    }
  } finally {
    await act(async () => root.unmount())
    useStageStore.setState({ palette })
    host.remove()
  }
})
