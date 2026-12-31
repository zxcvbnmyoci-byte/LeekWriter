import type { WritingLanguage } from './writing-language'

export function renderMarkdownChapter(
  chapterNumber: number,
  title: string,
  content: string,
  writingLanguage: WritingLanguage,
): string {
  title = stripChapterNumber(title)
  const chapterTitle = writingLanguage === 'en-US'
    ? `Chapter ${chapterNumber}${title ? ` ${title}` : ''}`
    : `第${chapterNumber}章${title ? ` ${title}` : ''}`
  const heading = `# ${chapterTitle}`
  const firstLineEnd = content.indexOf('\n')
  const firstLine = content
    .slice(0, firstLineEnd === -1 ? content.length : firstLineEnd)
    .replace(/\r$/u, '')
  const firstAtxHeading = firstLine.match(/^ {0,3}#{1,6}[ \t]+(.+?)(?:[ \t]+#+)?[ \t]*$/u)

  if (firstAtxHeading?.[1]?.trim() === chapterTitle) {
    return `${heading}${firstLineEnd === -1 ? '' : content.slice(firstLineEnd)}`
  }
  return `${heading}\n\n${content}`
}

export function stripChapterNumber(title: string) {
  return title.trim().replace(/^(?:第\s*[一二三四五六七八九十百千万零〇两\d０-９]+\s*[章节回集]|Chapter\s+[\d０-９]+)(?:[\s：:·—-]+|$)/i, '').trim()
}
