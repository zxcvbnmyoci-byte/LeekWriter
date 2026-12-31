import type { NovelConfig } from '../../../shared/ipc-channels'
import type { GeneratableField } from '../../../services/workflows/commands/generate-field.command'
import { AI_SOURCE_FIELDS, type AiSourceField } from '../../../shared/novel-config-ai-sources'

type Pair = readonly [string, string]

export const POV_OPTIONS: readonly (readonly [NovelConfig['narrativePOV'], Pair])[] = [
  ['third_limited', ['第三人称有限', 'Third-person limited']],
  ['first_person', ['第一人称', 'First person']],
  ['third_omniscient', ['第三人称全知', 'Third-person omniscient']],
  ['multi_pov', ['多视角轮换', 'Multiple POV']],
]

export const STRUCTURE_OPTIONS: readonly (readonly [NovelConfig['plotStructure'], Pair])[] = [
  ['three_act', ['三幕结构', 'Three-act']],
  ['heros_journey', ['英雄之旅', 'Hero’s journey']],
  ['save_the_cat', ['节拍表', 'Beat sheet']],
  ['kishotenketsu', ['起承转合', 'Kishōtenketsu']],
  ['multi_thread', ['多线叙事', 'Multi-thread']],
  ['freeform', ['自由结构', 'Freeform']],
]

export const LENGTH_PRESETS = [
  { key: 'long', label: ['长篇', 'Novel'], chapters: 100, words: 3000 },
  { key: 'medium', label: ['中篇', 'Novella'], chapters: 30, words: 2000 },
  { key: 'short', label: ['短篇', 'Short story'], chapters: 1, words: 5000 },
  { key: 'script', label: ['短剧剧本', 'Short drama'], chapters: 60, words: 600 },
] as const

/** aiField：可单独让 AI 生成的字段。 */
export type SheetField = { id: AiSourceField; name: Pair; desc: Pair; placeholder: Pair; aiField?: GeneratableField }

const SHEET_COPY: Record<AiSourceField, Omit<SheetField, 'id'>> = {
  protagonistProfile: { name: ['主角人设', 'Protagonist'], aiField: 'protagonistProfile',
    desc: ['性格、来历与核心目标，供作者与外部 Agent（MCP）参考。', 'Personality, backstory and goal for you and external Agents via MCP.'],
    placeholder: ['主角的性格特征、背景故事、核心目标……', 'Personality traits, backstory, central goal…'] },
  worldSetting: { name: ['世界观', 'World'], aiField: 'worldSetting',
    desc: ['背景、时代与力量体系；某章必须写到的内容另起一行写【第N章必现】。', 'Background, era and power system. Put must-show details on their own line as 【第N章必现】.'],
    placeholder: ['故事发生的背景、时代、社会结构……', 'Where and when the story happens, and how its world works…'] },
  goldenFinger: { name: ['金手指', 'Core hook'], aiField: 'goldenFinger',
    desc: ['主角与众不同的优势或故事的核心卖点。', 'The protagonist’s distinctive edge, or the story’s core hook.'],
    placeholder: ['获取方式、核心能力、成长路径……', 'How it is gained, what it does, how it grows…'] },
  writingStyle: { name: ['文风', 'Writing style'], aiField: 'writingStyle',
    desc: ['写稿、修稿及外部 Agent 通过 MCP 协作时参考的风格要求。', 'Style requirements for drafting, revising and Agent MCP collaboration.'],
    placeholder: ['句子长短、用词、节奏、叙述距离……', 'Sentence length, diction, rhythm, narrative distance…'] },
  globalGuidance: { name: ['全局写作要求', 'Global guidance'], aiField: 'globalGuidance',
    desc: ['贯穿全书的规则：禁忌、节奏、必须遵守的写法。', 'Book-wide rules: what to avoid, pacing, house style.'],
    placeholder: ['全局的写作风格要求、禁忌事项、特殊规则……', 'Style requirements, restrictions, special rules…'] },
  referenceWorks: { name: ['参考作品', 'References'],
    desc: ['参考哪些作品的风格、设定或机制。', 'Works whose style, setting or mechanics to draw on.'],
    placeholder: ['如：参考《证道》的修炼体系', 'e.g. the magic system of a favourite series'] },
}

/** 顺序与 AI 来源标记的字段表一致。 */
export const SHEET_FIELDS: readonly SheetField[] = AI_SOURCE_FIELDS.map(id => ({ id, ...SHEET_COPY[id] }))
