import { zhCN } from './zh-CN'
import { toTraditionalChinese } from '../zh-traditional'
import type { MessageKey } from './en-US'

const generated = Object.fromEntries(
  Object.entries(zhCN).map(([key, value]) => [key, toTraditionalChinese(value)]),
) as Record<MessageKey, string>

export const zhTW: Record<MessageKey, string> = {
  ...generated,
  'app.windowTitle': 'LeekWriter — 本地長篇小說寫作工作台',
}
