import { pluralEn } from './plural-en'

export const DEFAULT_CHAPTERS_PER_VOLUME = 100

export interface ChapterVolumeItem {
  number: number
  title?: string
  phase?: string
  draft?: { wordCount?: number } | null
}

export interface ChapterVolumeGroup<T extends ChapterVolumeItem = ChapterVolumeItem> {
  volumeIndex: number
  startChapter: number
  endChapter: number
  customTitle: string
  chapters: T[]
  totalWords: number
  finalizedCount: number
}

const CN_DIGITS = ['零', '一', '二', '三', '四', '五', '六', '七', '八', '九'] as const

/** 将卷号转为中文序号（1→一、10→十、12→十二、20→二十；大于 99 保留阿拉伯数字）。 */
export function formatChineseVolumeNumber(num: number): string {
  if (!Number.isInteger(num) || num <= 0) return String(num)
  if (num < 10) return CN_DIGITS[num]
  if (num === 10) return '十'
  if (num < 20) return `十${CN_DIGITS[num % 10]}`
  if (num < 100) {
    const tens = Math.floor(num / 10)
    const ones = num % 10
    return `${CN_DIGITS[tens]}十${ones === 0 ? '' : CN_DIGITS[ones]}`
  }
  return String(num)
}

/** 根据章号计算所属分卷编号（1-based，每 volumeSize 章一卷；第 0 章序章归入第一卷）。 */
export function volumeIndexForChapter(
  chapterNumber: number,
  volumeSize = DEFAULT_CHAPTERS_PER_VOLUME,
): number {
  const safeSize = Math.max(1, Math.floor(volumeSize))
  if (chapterNumber <= 0) return 1
  return Math.floor((chapterNumber - 1) / safeSize) + 1
}

/** 按每 N 章（默认 100 章）将章节列表分组并统计每卷字数与定稿数。 */
export function groupChaptersByVolume<T extends ChapterVolumeItem>(
  chapters: readonly T[],
  customTitles: Readonly<Record<number, string>> = {},
  volumeSize = DEFAULT_CHAPTERS_PER_VOLUME,
): ChapterVolumeGroup<T>[] {
  if (chapters.length === 0) return []
  const safeSize = Math.max(1, Math.floor(volumeSize))
  const buckets = new Map<number, T[]>()
  for (const chapter of chapters) {
    const idx = volumeIndexForChapter(chapter.number, safeSize)
    const bucket = buckets.get(idx)
    if (bucket) bucket.push(chapter)
    else buckets.set(idx, [chapter])
  }

  return [...buckets.entries()]
    .sort((a, b) => a[0] - b[0])
    .map(([volumeIndex, items]) => {
      const sorted = [...items].sort((a, b) => a.number - b.number)
      const startChapter = (volumeIndex - 1) * safeSize + 1
      const endChapter = volumeIndex * safeSize
      let totalWords = 0
      let finalizedCount = 0
      for (const item of sorted) {
        totalWords += item.draft?.wordCount ?? 0
        if (item.phase === 'final') finalizedCount += 1
      }
      return {
        volumeIndex,
        startChapter,
        endChapter,
        customTitle: (customTitles[volumeIndex] ?? '').trim(),
        chapters: sorted,
        totalWords,
        finalizedCount,
      }
    })
}

/** 生成分卷展示标题：有自定义卷名时自动补全「第X卷·」，否则显示章号区间。 */
export function formatVolumeHeading(
  volumeIndex: number,
  startChapter: number,
  endChapter: number,
  customTitle: string,
  text: (zh: string, en: string) => string,
): string {
  const trimmed = customTitle.trim()
  const cn = formatChineseVolumeNumber(volumeIndex)
  if (trimmed) {
    if (/^(第|卷|Vol\.?\s*\d)/i.test(trimmed)) return trimmed
    return text(`第${cn}卷·${trimmed}`, `Vol. ${volumeIndex} · ${trimmed}`)
  }
  return text(`第${cn}卷（${startChapter}–${endChapter}章）`, `Vol. ${volumeIndex} (Ch. ${startChapter}–${endChapter})`)
}

/** 格式化按卷字数与章数摘要。 */
export function formatVolumeStats(
  chapterCount: number,
  totalWords: number,
  text: (zh: string, en: string) => string,
): string {
  const countLabel = text(`${chapterCount}章`, `${chapterCount} ${pluralEn(chapterCount, 'ch.')}`)
  if (totalWords <= 0) return countLabel
  const wordLabel = totalWords >= 10_000
    ? text(`${(totalWords / 10_000).toFixed(1)}万字`, `${(totalWords / 1_000).toFixed(1)}k`)
    : text(`${totalWords.toLocaleString()}字`, `${totalWords.toLocaleString()}w`)
  return `${countLabel} · ${wordLabel}`
}
