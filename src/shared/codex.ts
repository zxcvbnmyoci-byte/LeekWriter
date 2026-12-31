import type { CharacterRole } from './character-role'
import type { CharacterRosterCharacterState } from './character-roster'

export type CodexCategory = 'character' | 'lore'

export interface CodexCharacterSnapshot {
  characterId?: string
  name: string
  role: CharacterRole
  gender?: string
  age?: string
  appearance?: string
  personality?: string
  background?: string
  abilities?: string
  motivation?: string
  relationships?: string
  arc?: string
  notes?: string
  currentState?: CharacterRosterCharacterState
}

export interface CodexLoreSources {
  worldSetting?: string
  worldbuilding?: string
  goldenFinger?: string
}

export interface CodexEntry {
  id: string
  name: string
  aliases: string[]
  category: CodexCategory
  role?: CharacterRole
  summary: string
  loreSource?: string
  character?: CodexCharacterSnapshot
}

export interface CodexMatch {
  from: number
  to: number
  term: string
  entryId: string
}

export interface CodexMention {
  entry: CodexEntry
  count: number
  matchedTerms: string[]
}

const MIN_TERM_LENGTH = 2
const MAX_TERM_LENGTH = 18

function escapeRegExp(value: string): string {
  return value.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
}

/**
 * 从角色名称提取可自动匹配的别名，例如：
 * 「曾泰来（曾二牛）」 → ['曾泰来（曾二牛）', '曾泰来', '曾二牛']
 * 「老葛(葛三针)」 → ['老葛(葛三针)', '老葛', '葛三针']
 */
export function extractAliasesFromName(rawName: string): string[] {
  const full = rawName.trim()
  if (!full) return []
  const set = new Set<string>()
  if (full.length >= MIN_TERM_LENGTH) set.add(full)

  const stripped = full.replace(/[（(][^）)]*[）)]/g, '').trim()
  if (stripped.length >= MIN_TERM_LENGTH) set.add(stripped)

  const parenRegex = /[（(]([^）)]+)[）)]/g
  let m: RegExpExecArray | null
  while ((m = parenRegex.exec(full)) !== null) {
    for (const part of m[1].split(/[、,，/／|]/)) {
      const clean = part.trim()
      if (clean.length >= MIN_TERM_LENGTH && clean.length <= MAX_TERM_LENGTH) {
        set.add(clean)
      }
    }
  }

  for (const part of stripped.split(/[、/／|]/)) {
    const clean = part.trim()
    if (clean.length >= MIN_TERM_LENGTH && clean.length <= MAX_TERM_LENGTH) {
      set.add(clean)
    }
  }

  return [...set]
}

const LORE_NOISE_PREFIX = /^(第[一二三四五六七八九十百千0-9]+[章节卷幕]|一[国宗门派境品]|二[国宗门派境品]|三[国宗门派境品]|四[国宗门派境品]|说明|备注|简介|概要|核心|背景|设定|规则|机制|特点|来源|作用|代价|限制|优势|缺陷|等级|体系|势力|地理|历史|境界)$/

/** 从世界观/金手指/世界设定文本中自动提取势力、法宝、体系词条。 */
export function extractLoreEntries(
  sources: CodexLoreSources,
  existingTerms: ReadonlySet<string>,
): CodexEntry[] {
  const blocks: Array<{ label: string; text: string }> = [
    { label: '世界观', text: sources.worldbuilding ?? '' },
    { label: '世界设定', text: sources.worldSetting ?? '' },
    { label: '金手指', text: sources.goldenFinger ?? '' },
  ]

  const entries: CodexEntry[] = []
  const seen = new Set<string>(existingTerms)

  const pushEntry = (rawTerm: string, summary: string, loreSource: string) => {
    const term = rawTerm.replace(/^[【「『《“"*\s]+|[】」』》”"*\s]+$/g, '').trim()
    if (term.length < MIN_TERM_LENGTH || term.length > 14) return
    if (LORE_NOISE_PREFIX.test(term)) return
    if (seen.has(term)) return
    if (/^\d+$/.test(term)) return
    seen.add(term)
    entries.push({
      id: `lore:${entries.length + 1}:${term}`,
      name: term,
      aliases: [term],
      category: 'lore',
      loreSource,
      summary: summary.trim().slice(0, 260),
    })
  }

  for (const block of blocks) {
    if (!block.text.trim()) continue
    const lines = block.text.split(/\r?\n/)
    for (const rawLine of lines) {
      const line = rawLine.replace(/^\s*(?:[-*•+]|\d+[.、)])\s*/, '').trim()
      if (!line) continue

      // 模式 1：如「一宗：玄真宗（齐国第一大宗…）」或「【玄真宗】：齐国第一大宗」或「玄真宗：齐国第一大宗」
      const colonMatch = /^([^：:]{1,18})[：:]\s*(.+)$/.exec(line)
      if (colonMatch) {
        const left = colonMatch[1].replace(/\*\*/g, '').trim()
        const right = colonMatch[2].trim()
        const rightTermMatch = /^([【「『《“"]?[\u4e00-\u9fa5A-Za-z0-9]{2,12}[】」』》”"]?)\s*[（(]/.exec(right)
        if (LORE_NOISE_PREFIX.test(left) && rightTermMatch) {
          pushEntry(rightTermMatch[1], line, block.label)
        } else if (!LORE_NOISE_PREFIX.test(left) && left.length >= MIN_TERM_LENGTH && left.length <= 12) {
          pushEntry(left, right || line, block.label)
        }
      }

      // 模式 2：书名号 / 方括号 / 引号中的法宝、功法、秘境（如「往生鉴」、《太虚剑经》、【玄真宗】）
      const quotedRegex = /[【「『《“]([\u4e00-\u9fa5A-Za-z0-9]{2,12})[】」』》”]/g
      let qm: RegExpExecArray | null
      while ((qm = quotedRegex.exec(line)) !== null) {
        pushEntry(qm[1], line, block.label)
      }
    }
  }

  return entries.slice(0, 120)
}

/** 将角色人际关系字段（支持纯文本或 JSON 关系数组）格式化为可读文本。 */
export function formatCharacterRelationships(raw: string | undefined): string {
  if (!raw || !raw.trim()) return ''
  const trimmed = raw.trim()
  if (!trimmed.startsWith('[')) return trimmed
  try {
    const parsed = JSON.parse(trimmed) as unknown
    if (!Array.isArray(parsed)) return trimmed
    const items = parsed.flatMap(item => {
      if (!item || typeof item !== 'object') return []
      const rec = item as Record<string, unknown>
      const target = typeof rec.targetName === 'string' && rec.targetName.trim()
        ? rec.targetName.trim()
        : typeof rec.target === 'string' && rec.target.trim()
          ? rec.target.trim()
          : ''
      const relation = typeof rec.relation === 'string' && rec.relation.trim()
        ? rec.relation.trim()
        : typeof rec.type === 'string' && rec.type.trim()
          ? rec.type.trim()
          : ''
      const note = typeof rec.description === 'string' && rec.description.trim()
        ? rec.description.trim()
        : typeof rec.note === 'string' && rec.note.trim()
          ? rec.note.trim()
          : ''
      if (!target && !relation) return []
      return [[target, relation, note].filter(Boolean).join(' · ')]
    })
    return items.length > 0 ? items.join('；') : ''
  } catch {
    return trimmed
  }
}

/** 合并角色卡与世界观词条，构建统一 Codex 词条库。 */
export function buildCodexEntries(
  characters: readonly CodexCharacterSnapshot[],
  loreSources?: CodexLoreSources,
): CodexEntry[] {
  const entries: CodexEntry[] = []
  const claimedTerms = new Set<string>()

  for (let idx = 0; idx < characters.length; idx++) {
    const ch = characters[idx]
    const aliases = extractAliasesFromName(ch.name)
    if (aliases.length === 0) continue
    for (const a of aliases) claimedTerms.add(a)
    const parts = [
      ch.personality?.trim(),
      ch.abilities?.trim(),
      ch.appearance?.trim(),
      ch.background?.trim(),
    ].filter(Boolean)
    entries.push({
      id: ch.characterId ? `char:${ch.characterId}` : `char:idx:${idx}:${ch.name}`,
      name: ch.name.trim(),
      aliases,
      category: 'character',
      role: ch.role,
      summary: parts.slice(0, 2).join('；').slice(0, 220),
      character: ch,
    })
  }

  if (loreSources) {
    entries.push(...extractLoreEntries(loreSources, claimedTerms))
  }

  return entries
}

/** 编译 Codex 词条库为单次最长优先正则，避免重复构造。 */
export function compileCodexMatcher(entries: readonly CodexEntry[]): {
  regex: RegExp | null
  termToEntryId: Map<string, string>
} {
  const termToEntryId = new Map<string, string>()
  for (const entry of entries) {
    for (const alias of entry.aliases) {
      const clean = alias.trim()
      if (clean.length < MIN_TERM_LENGTH) continue
      if (!termToEntryId.has(clean)) {
        termToEntryId.set(clean, entry.id)
      }
    }
  }
  const sortedTerms = [...termToEntryId.keys()].sort((a, b) => b.length - a.length)
  if (sortedTerms.length === 0) return { regex: null, termToEntryId }
  const pattern = sortedTerms.map(escapeRegExp).join('|')
  return { regex: new RegExp(pattern, 'g'), termToEntryId }
}

/** 在文本中查找所有不重叠的 Codex 词条命中位置（最长词优先）。 */
export function findCodexMatches(
  text: string,
  entries: readonly CodexEntry[],
  maxMatches = 800,
): CodexMatch[] {
  if (!text || entries.length === 0) return []
  const { regex, termToEntryId } = compileCodexMatcher(entries)
  if (!regex) return []
  const matches: CodexMatch[] = []
  let m: RegExpExecArray | null
  while ((m = regex.exec(text)) !== null) {
    const term = m[0]
    if (!term) {
      regex.lastIndex += 1
      continue
    }
    const entryId = termToEntryId.get(term)
    if (entryId) {
      matches.push({ from: m.index, to: m.index + term.length, term, entryId })
      if (matches.length >= maxMatches) break
    }
  }
  return matches
}

/** 汇总某段文本中出现的所有 Codex 词条及其命中次数。 */
export function collectMentionedCodex(
  text: string,
  entries: readonly CodexEntry[],
): CodexMention[] {
  const matches = findCodexMatches(text, entries, 2000)
  if (matches.length === 0) return []
  const entryMap = new Map(entries.map(e => [e.id, e]))
  const acc = new Map<string, { entry: CodexEntry; count: number; terms: Set<string> }>()
  for (const match of matches) {
    const entry = entryMap.get(match.entryId)
    if (!entry) continue
    const existing = acc.get(entry.id)
    if (existing) {
      existing.count += 1
      existing.terms.add(match.term)
    } else {
      acc.set(entry.id, { entry, count: 1, terms: new Set([match.term]) })
    }
  }
  return [...acc.values()]
    .sort((a, b) => {
      if (a.entry.category !== b.entry.category) return a.entry.category === 'character' ? -1 : 1
      return b.count - a.count
    })
    .map(item => ({
      entry: item.entry,
      count: item.count,
      matchedTerms: [...item.terms],
    }))
}

const ROLE_ZH: Record<CharacterRole, string> = {
  protagonist: '主角',
  supporting: '配角',
  antagonist: '反派',
  minor: '龙套',
}

/** 将本章命中的 Codex 词条导出为结构化 Markdown 摘要（供粘贴给 AI 或通过 MCP 返回）。 */
export function formatCodexSummaryMarkdown(
  chapterNumber: number | undefined,
  mentions: readonly CodexMention[],
): string {
  const heading = chapterNumber !== undefined
    ? `# 第 ${chapterNumber} 章涉及设定摘要（Codex）`
    : '# 当前文稿涉及设定摘要（Codex）'
  if (mentions.length === 0) {
    return `${heading}\n\n（未在当前内容中检测到已录入的角色或世界观设定词条。）`
  }

  const lines: string[] = [heading, '']
  const charMentions = mentions.filter(m => m.entry.category === 'character')
  const loreMentions = mentions.filter(m => m.entry.category === 'lore')

  if (charMentions.length > 0) {
    lines.push(`## 出场/提及角色（${charMentions.length} 位）`, '')
    for (const { entry, count } of charMentions) {
      const ch = entry.character
      const roleLabel = ch ? ROLE_ZH[ch.role] ?? ch.role : ''
      lines.push(`### ${entry.name}${roleLabel ? `（${roleLabel}）` : ''} · 提及 ${count} 次`)
      if (ch?.personality) lines.push(`- 性格：${ch.personality.trim()}`)
      if (ch?.appearance) lines.push(`- 外貌：${ch.appearance.trim()}`)
      if (ch?.abilities) lines.push(`- 能力/功法：${ch.abilities.trim()}`)
      const rel = formatCharacterRelationships(ch?.relationships)
      if (rel) lines.push(`- 关系：${rel}`)
      const st = ch?.currentState
      if (st) {
        const stateParts = [
          st.powerLevel ? `境界/实力：${st.powerLevel}` : '',
          st.location ? `位置：${st.location}` : '',
          st.physicalState ? `身体：${st.physicalState}` : '',
          st.mentalState ? `心境：${st.mentalState}` : '',
          st.keyItems ? `随身物品：${st.keyItems}` : '',
          st.recentEvents ? `近期动态：${st.recentEvents}` : '',
        ].filter(Boolean)
        if (stateParts.length > 0) {
          const chSuffix = st.updatedAtChapter > 0 ? `（第 ${st.updatedAtChapter} 章更新）` : ''
          lines.push(`- 当前状态${chSuffix}：${stateParts.join('；')}`)
        }
      }
      lines.push('')
    }
  }

  if (loreMentions.length > 0) {
    lines.push(`## 涉及世界观 / 势力 / 物品词条（${loreMentions.length} 条）`, '')
    for (const { entry, count } of loreMentions) {
      const src = entry.loreSource ? `[${entry.loreSource}] ` : ''
      lines.push(`- **${entry.name}**（${src}提及 ${count} 次）：${entry.summary}`)
    }
    lines.push('')
  }

  return lines.join('\n').trim()
}
