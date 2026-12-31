import path from 'node:path'

export const PRODUCT_NAME = 'LeekWriter'
export const PRODUCT_NAMES = [PRODUCT_NAME]
export const WINDOWS_EXECUTABLE_NAME = `${PRODUCT_NAME}.exe`
export const WINDOWS_PROCESS_TARGET_NAMES = [WINDOWS_EXECUTABLE_NAME, PRODUCT_NAME, 'leekwriter']

export function resolveWindowsExecutable(directory) {
  return path.join(directory, WINDOWS_EXECUTABLE_NAME)
}

export const resolvePackagedWindowsExecutable = resolveWindowsExecutable

export function resolveMacExecutable(appBundle) {
  return path.join(appBundle, 'Contents', 'MacOS', PRODUCT_NAME)
}
