export interface GlobalSearchScope {
  prose: boolean
  includeFinalized: boolean
  outlineAndBlueprints: boolean
  draftVariants: boolean
  characters: boolean
}

export interface GlobalSearchQuery {
  query: string
  isRegex: boolean
  caseSensitive: boolean
  scope: GlobalSearchScope
}

export interface GlobalSearchSnippet {
  line: number
  before: string
  match: string
  after: string
}

export type GlobalSearchTargetKind =
  | 'prose'
  | 'blueprint'
  | 'outline'
  | 'draft-variant'
  | 'character'

export interface GlobalSearchMatchTarget {
  kind: GlobalSearchTargetKind
  id: string
  label: string
  sublabel?: string
  chapterNumber?: number
  characterId?: string
  readonly?: boolean
  matchCount: number
  snippets: GlobalSearchSnippet[]
}

export interface GlobalSearchResponse {
  totalMatches: number
  matchedTargets: number
  finalizedMatchCount: number
  results: GlobalSearchMatchTarget[]
  error?: string
}

export interface GlobalReplaceRequest extends GlobalSearchQuery {
  replacement: string
}

export type GlobalReplaceTouchedResource = 'drafts' | 'blueprints' | 'setup' | 'characterCards' | 'plot'

export interface GlobalReplaceResponse {
  success: boolean
  replacedOccurrences: number
  updatedTargets: number
  skippedFinalizedCount: number
  touchedResources: GlobalReplaceTouchedResource[]
  error?: string
}

export const DEFAULT_GLOBAL_SEARCH_SCOPE: GlobalSearchScope = {
  prose: true,
  includeFinalized: false,
  outlineAndBlueprints: true,
  draftVariants: false,
  characters: false,
}

function escapeRegExp(value: string): string {
  return value.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
}

/** 编译全局查找正则，校验语法并防止非法或空模式。 */
export function compileGlobalSearchRegex(
  query: string,
  options: { isRegex: boolean; caseSensitive: boolean },
): { regex: RegExp | null; error?: string } {
  if (!query) return { regex: null }
  const flags = options.caseSensitive ? 'gu' : 'giu'
  try {
    const source = options.isRegex ? query : escapeRegExp(query)
    const regex = new RegExp(source, flags)
    // 防止零宽正则（例如 .* 或 ^）在整本书上引发无意义死循环或爆炸式替换
    if (options.isRegex && regex.test('')) {
      return { regex: null, error: 'REGEX_MATCHES_EMPTY' }
    }
    regex.lastIndex = 0
    return { regex }
  } catch (err) {
    return { regex: null, error: err instanceof Error ? err.message : String(err) }
  }
}

/** 扫描一段文本中的全部命中次数，并截取前 maxSnippets 条带行号的上下文片段。 */
export function extractMatchSnippets(
  text: string,
  regex: RegExp,
  maxSnippets = 4,
): { matchCount: number; snippets: GlobalSearchSnippet[] } {
  if (!text) return { matchCount: 0, snippets: [] }
  const cloned = new RegExp(regex.source, regex.flags)
  let matchCount = 0
  const snippets: GlobalSearchSnippet[] = []
  let line = 1
  let lastScannedIdx = 0

  let m: RegExpExecArray | null
  while ((m = cloned.exec(text)) !== null) {
    const matched = m[0]
    if (!matched) {
      cloned.lastIndex += 1
      continue
    }
    matchCount += 1
    if (snippets.length < maxSnippets) {
      for (let i = lastScannedIdx; i < m.index; i++) {
        if (text.charCodeAt(i) === 10) line += 1
      }
      lastScannedIdx = m.index
      const lineStart = text.lastIndexOf('\n', m.index - 1) + 1
      const rawLineEnd = text.indexOf('\n', m.index + matched.length)
      const lineEnd = rawLineEnd === -1 ? text.length : rawLineEnd
      const beforeStart = Math.max(lineStart, m.index - 28)
      const afterEnd = Math.min(lineEnd, m.index + matched.length + 32)
      const beforePrefix = beforeStart > lineStart ? '…' : ''
      const afterSuffix = afterEnd < lineEnd ? '…' : ''
      snippets.push({
        line,
        before: beforePrefix + text.slice(beforeStart, m.index),
        match: matched,
        after: text.slice(m.index + matched.length, afterEnd) + afterSuffix,
      })
    }
  }

  return { matchCount, snippets }
}

/** 安全替换文本：普通文本模式按字面量替换（不解析 $1/$&），正则模式支持捕获组替换。 */
export function replaceTextWithRegex(
  text: string,
  regex: RegExp,
  replacement: string,
  isRegex: boolean,
): { next: string; count: number } {
  if (!text) return { next: text, count: 0 }
  const cloned = new RegExp(regex.source, regex.flags)
  let count = 0
  const next = isRegex
    ? text.replace(cloned, (...args) => {
        count += 1
        const matchStr = args[0] as string
        // 使用单次非全局正则以支持 $1, $2, $& 等标准捕获组替换
        const singleFlags = regex.flags.replace('g', '')
        return matchStr.replace(new RegExp(regex.source, singleFlags), replacement)
      })
    : text.replace(cloned, () => {
        count += 1
        return replacement
      })
  return { next, count }
}
