import { describe, expect, it } from 'vitest'
import { splitDocumentIntoChapters as split } from '../manuscript-import'

describe('原稿分章', () => {
  it('导言、空章和跳号各自保留，没有多出的第 1 章', () => {
    const result = split('\uFEFF书名\r\n简介\r\n序章\r\n前文\r\n第1章\n正文\n第29章 风\n甲\n第31章\n乙\n第50章\n第51章\n　　第54章：归来\n丙', '书.txt', 'txt', true)
    expect(result.introduction).toBe('书名\n简介\n序章\n前文')
    expect(result.chapters.map(ch => ch.chapterNumber)).toEqual([1, 29, 31, 50, 51, 54])
    expect(result.chapters.map(ch => ch.content)).toEqual(['正文', '甲', '乙', '', '', '丙'])
    expect(result.chapters.at(-1)?.title).toBe('归来')
  })

  it('编号标题优先于 Markdown 书名、卷标题和代码块', () => {
    const result = split('# 书名\n## 第一卷\n~~~\n第1章 示例\n~~~\n## 第 十二 章 起程\n正文\n### 小标题\n## Chapter 15. Home\nBack', 'book.md', 'markdown', true)
    expect(result.introduction).toContain('第一卷')
    expect(result.chapters.map(ch => [ch.chapterNumber, ch.title])).toEqual([[12, '起程'], [15, 'Home']])
    expect(result.chapters[0].content).toContain('小标题')
  })

  it('目录、简介和卷首资料合并，保留第一章正文', () => {
    const result = split('简介\n目 录\n第一章 春\n第二章 夏\n第一章 春\n花开\n第二章 夏\n结果', 'a.txt', 'txt', true)
    expect(result.introduction).toBe('简介\n目 录\n第一章 春\n第二章 夏')
    expect(result.chapters.map(ch => ch.content)).toEqual(['花开', '结果'])
  })

  it('不凭空添加导言，重复章号也不覆盖', () => {
    const result = split('第１章\n一\n第１章\n二\n第一百零二章\n三', 'a.txt', 'txt', true)
    expect(result.introduction).toBe('')
    expect(result.chapters.map(ch => ch.chapterNumber)).toEqual([1, 2, 102])
  })

  it('未分章和关闭自动分章的稿件保留为一章', () => {
    for (const [source, auto] of [['这是短篇', true], ['简介\n第一章\n内容', false]] as const) {
      const result = split(source, '短篇.txt', 'txt', auto)
      expect(result.introduction).toBe('')
      expect(result.chapters).toMatchObject([{ chapterNumber: 1, title: '短篇', content: source }])
    }
  })
})
