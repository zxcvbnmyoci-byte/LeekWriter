import type { SettingsSection } from '../../../stores/layout-store'

type Pair = readonly [string, string]

export interface SettingsPageSpec {
  id: SettingsSection
  name: Pair
  lede: Pair
}

/** 常用、MCP、备份与关于（已移除内置 AI 模型与提示词设置，完整保留 Agent MCP）。 */
export const SETTINGS_GROUPS: readonly { id: string; name: Pair; pages: readonly SettingsPageSpec[] }[] = [
  { id: 'common', name: ['常用', 'Common'], pages: [
    { id: 'appearance', name: ['软件外观', 'Appearance'], lede: ['切换护眼主题、字体与界面缩放，改动立即生效。', 'Switch eye-care themes, fonts and zoom. Changes apply right away.'] },
    { id: 'leekwriter-mcp', name: ['Agent MCP', 'Agent MCP'], lede: ['让外部 Agent 通过 MCP 协议读写创作或修改你的作品。', 'Let external Agents read, write, create, or revise your books via MCP.'] },
  ] },
  { id: 'other', name: ['数据与关于', 'Data & About'], pages: [
    { id: 'backup', name: ['项目备份', 'Project backup'], lede: ['将作品备份到本机或坚果云。恢复时会创建新副本，保留原作品。', 'Back up your book locally or to Nutstore. Restoring creates a new copy and keeps the original.'] },
    { id: 'about', name: ['关于', 'About'], lede: ['应用版本与简介。', 'Application version and information.'] },
  ] },
]

export const SETTINGS_PAGES: readonly SettingsPageSpec[] = SETTINGS_GROUPS.flatMap(group => group.pages)

/** 坚果云快捷入口定位到项目备份页内的同步区域。 */
export function settingsPageFor(section: SettingsSection): SettingsSection {
  return section === 'nutstore' ? 'backup' : section
}
