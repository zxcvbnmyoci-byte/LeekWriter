import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { expect, it, vi } from 'vitest'
import { page } from 'vitest/browser'
import { installTauriDesktopApi } from '../../../services/tauri-desktop-api'
import RendererStartup from '../RendererStartup'

it('桌面 WebView 没有空闲回调时，启动后仍可从书架进入新建作品', async () => {
  const globalGeneration = crypto.randomUUID()
  vi.stubGlobal('requestIdleCallback', undefined)
  vi.stubGlobal('cancelIdleCallback', undefined)
  vi.stubGlobal('leekWriterAPI', undefined)
  vi.stubGlobal('__TAURI__', {
    core: {
      async invoke(_command: string, { channel }: { channel: string }) {
        switch (channel) {
          case 'startup:get-state':
            return { state: 'ready', globalGeneration, appearanceRevisionFloor: 0 }
          case 'startup:appearance-ack': return true
          case 'project:recent-list': return []
          case 'config:get': return { locale: 'zh-CN', theme: 'light', models: [] }
          default: return null
        }
      },
    },
  })
  const host = document.body.appendChild(document.createElement('div'))
  const root = createRoot(host)
  try {
    installTauriDesktopApi()
    root.render(<StrictMode><RendererStartup /></StrictMode>)
    const newBook = page.getByRole('button', { name: '新建作品', exact: true })
    await expect.element(newBook).toBeVisible()
    await newBook.click()
    await expect.element(page.getByRole('button', { name: '创建作品' })).toBeVisible()
  } finally {
    root.unmount()
    host.remove()
    vi.unstubAllGlobals()
  }
})
