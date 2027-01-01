import type { LeekWriterAPI } from '../shared/desktop-api'
import {
  assertAllowedEventChannel,
  assertAllowedInvokeChannel,
  assertAllowedSendChannel,
} from '../shared/ipc-whitelist'

interface TauriGlobalCore {
  invoke: <T = unknown>(cmd: string, args?: Record<string, unknown>) => Promise<T>
}

interface TauriGlobalEvent {
  listen: <T = unknown>(
    event: string,
    handler: (event: { event: string; payload: T }) => void,
  ) => Promise<() => void>
  once: <T = unknown>(
    event: string,
    handler: (event: { event: string; payload: T }) => void,
  ) => Promise<() => void>
}

interface TauriGlobal {
  core?: TauriGlobalCore
  event?: TauriGlobalEvent
}

declare global {
  interface Window {
    __TAURI__?: TauriGlobal
  }
}

/**
 * Tauri 2 桌面桥接层：在 Tauri 运行时自动挂载与 Electron preload 完全一致的 window.leekWriterAPI，
 * 让全部 React 页面、Store 与 IPC 客户端零修改运行在 Rust 后端上。
 */
export function installTauriDesktopApi(): void {
  if (typeof window === 'undefined') return
  if (window.leekWriterAPI) return
  const tauri = window.__TAURI__
  if (!tauri?.core?.invoke) return

  const core = tauri.core
  const eventApi = tauri.event
  let currentZoomLevel = 0

  const applyZoomFactor = (factor: number) => {
    const safe = Math.max(0.7, Math.min(1.6, factor))
    currentZoomLevel = Math.log(safe) / Math.log(1.2)
    document.documentElement.style.zoom = String(safe)
  }

  const api: LeekWriterAPI = {
    invoke: (channel: string, ...args: unknown[]) => {
      assertAllowedInvokeChannel(channel)
      return core.invoke('ipc_dispatch', { channel, args })
    },
    on: (channel: string, callback: (...args: unknown[]) => void) => {
      assertAllowedEventChannel(channel)
      if (!eventApi?.listen) return () => {}
      let disposed = false
      let unlisten: (() => void) | null = null
      void eventApi.listen(channel, ev => {
        if (!disposed) callback(ev.payload)
      }).then(fn => {
        if (disposed) fn()
        else unlisten = fn
      }).catch(() => undefined)
      return () => {
        disposed = true
        unlisten?.()
      }
    },
    once: (channel: string, callback: (...args: unknown[]) => void) => {
      assertAllowedEventChannel(channel)
      if (!eventApi?.once) return
      void eventApi.once(channel, ev => {
        callback(ev.payload)
      }).catch(() => undefined)
    },
    send: (channel: string, ...args: unknown[]) => {
      assertAllowedSendChannel(channel)
      void core.invoke('ipc_dispatch', { channel, args }).catch(() => undefined)
    },
    setZoomLevel: (level: number) => {
      currentZoomLevel = level
      applyZoomFactor(Math.pow(1.2, level))
    },
    setZoomFactor: (factor: number) => {
      applyZoomFactor(factor)
    },
    getZoomLevel: () => currentZoomLevel,
  }

  window.leekWriterAPI = api
}
