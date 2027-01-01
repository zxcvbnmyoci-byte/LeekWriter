/** The single desktop bridge exposed by the Tauri desktop runtime. Project authorization stays in Rust backend. */
export interface LeekWriterAPI {
  invoke: (channel: string, ...args: unknown[]) => Promise<unknown>
  on: (channel: string, callback: (...args: unknown[]) => void) => () => void
  once: (channel: string, callback: (...args: unknown[]) => void) => void
  send: (channel: string, ...args: unknown[]) => void
  setZoomLevel: (level: number) => void
  setZoomFactor: (factor: number) => void
  getZoomLevel: () => number
}

declare global {
  interface Window {
    leekWriterAPI?: LeekWriterAPI
  }
}
