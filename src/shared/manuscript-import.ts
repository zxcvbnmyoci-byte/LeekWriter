import { countDraftUnits } from './draft-units'

export type ImportKind = 'txt' | 'markdown'

interface Heading {
  line: number
  label: string
  number?: number
  title?: string
  extra?: boolean
}

function parseNumber(token: string) {
  const digits = token.normalize('NFKC').replace(/[零〇一二三四五六七八九两]/gu, c =>
    String(c === '两' ? 2 : c === '〇' ? 0 : '零一二三四五六七八九'.indexOf(c)))
  if (/^\d+$/.test(digits)) return Number(digits)
  const units: Record<string, number> = { 十: 10, 百: 100, 千: 1000, 万: 10000 }
  let sum = 0
  let section = 0
  let digit = 0
  for (const c of digits) {
    if (c === '万') {
      sum += (section + digit || 1) * 10000
      section = digit = 0
    } else if (units[c]) {
      section += (digit || 1) * units[c]
      digit = 0
    } else digit = Number(c)
  }
  return sum + section + digit
}

function headings(lines: string[], kind: ImportKind) {
  const result: Heading[] = []
  let fence = ''
  for (const [line, value] of lines.entries()) {
    const raw = value.trim()
    if (kind === 'markdown') {
      const marker = /^(\x60{3,}|~{3,})/.exec(raw)?.[1]
      if (marker && !fence) { fence = marker; continue }
      if (fence) {
        if (marker?.startsWith(fence) && marker === raw) fence = ''
        continue
      }
    }
    if (!raw || raw.length > 120) continue
    const hash = /^#{1,6}\s+(.+?)(?:\s+#+)?$/.exec(raw)
    const label = hash?.[1].trim() ?? raw
    const match = /^第\s*([零〇一二三四五六七八九十百千万两\d０-９]+)\s*[章回集节](.*)$/u.exec(label)
      ?? /^chapter\s+([\d０-９]+)(?=$|[\s.:：·—–-])(.*)$/i.exec(label)
    if (match) {
      const number = parseNumber(match[1])
      if (number > 0 && number <= 1_000_000) {
        const title = match[2].replace(/^[\s.、:：·—–-]+/u, '')
        result.push({ line, label, number, title })
      }
    } else if (/^(?:番外|尾声|后记|终章|epilogue)(?:$|[\s\d一二三四五六七八九十：:·—-])/i.test(label)) {
      result.push({ line, label, extra: true })
    } else if (hash || /^(?:序言|序章|前言|导言|楔子|引子|prologue)(?:$|[\s：:·—-])/i.test(label)) {
      result.push({ line, label })
    }
  }
  return result
}

/** 编号标题优先。导言独立保存，空章保留，跳号不补空章。 */
export function splitDocumentIntoChapters(rawText: string, fileName: string, kind: ImportKind, autoSplit: boolean) {
  const normalized = rawText.replace(/^\uFEFF/, '').replace(/\r\n?/g, '\n')
  const lines = normalized.split('\n')
  const all = autoSplit ? headings(lines, kind) : []
  const numbered = all.filter(h => h.number !== undefined)
  let first = numbered[0]
  // 目录中的标题会在正文再次出现。只在有目录标志、且同章号再次出现时跳过目录。
  if (first && lines.slice(0, first.line).some(line => /^(?:#{1,6}\s*)?(?:目\s*录|table of contents|contents)\s*[:：]?$/i.test(line.trim()))) {
    first = numbered.find(h => h.line > first.line && h.number === first.number) ?? first
  }
  const markers = first
    ? all.filter(h => h.line >= first.line && (h.number !== undefined || h.extra))
    : all
  const make = (chapterNumber: number, title: string, content: string) =>
    ({ chapterNumber, title, content, wordCount: countDraftUnits(content) })
  if (!markers.length) {
    const body = normalized.trim()
    return {
      introduction: '',
      chapters: body ? [make(1, fileName.replace(/\.[^.]+$/, '') || '导入章节', body)] : [],
    }
  }
  const prefix = lines.slice(0, markers[0].line).join('\n').replace(/^\n+|\n+$/g, '')
  let previous = 0
  const chapters = markers.map((marker, index) => {
    // 分卷重新编号或重号时保留原题，顺排为独立章节，绝不覆盖前文。
    const sourceNumber = marker.number ?? 0
    const useNumber = sourceNumber > previous
    const chapterNumber = useNumber ? sourceNumber : previous + 1
    previous = chapterNumber
    const title = useNumber ? marker.title || marker.label : marker.label
    const body = lines.slice(marker.line + 1, markers[index + 1]?.line).join('\n').trim()
    return make(chapterNumber, title, body)
  })
  return { introduction: prefix.trim() ? prefix : '', chapters }
}
