import { describe, expect, it } from 'vitest'
import {
  DEFAULT_CHAPTERS_PER_VOLUME,
  formatChineseVolumeNumber,
  formatVolumeHeading,
  formatVolumeStats,
  groupChaptersByVolume,
  volumeIndexForChapter,
} from '../chapter-volumes'

const zhText = (zh: string) => zh
const enText = (_zh: string, en: string) => en

describe('chapter-volumes (every 100 chapters collapsible grouping)', () => {
  it('computes 1-based volume index every 100 chapters and folds chapter 0 into volume 1', () => {
    expect(DEFAULT_CHAPTERS_PER_VOLUME).toBe(100)
    expect(volumeIndexForChapter(0)).toBe(1)
    expect(volumeIndexForChapter(1)).toBe(1)
    expect(volumeIndexForChapter(100)).toBe(1)
    expect(volumeIndexForChapter(101)).toBe(2)
    expect(volumeIndexForChapter(200)).toBe(2)
    expect(volumeIndexForChapter(201)).toBe(3)
  })

  it('groups chapters into 100-chapter volumes and aggregates per-volume word counts', () => {
    const chapters = [
      { number: 1, title: '一', phase: 'final', draft: { wordCount: 3000 } },
      { number: 52, title: '五十二', phase: 'draft', draft: { wordCount: 2500 } },
      { number: 100, title: '一百', phase: 'draft', draft: { wordCount: 4500 } },
      { number: 101, title: '一百零一', phase: 'draft', draft: { wordCount: 3200 } },
      { number: 205, title: '二百零五', phase: 'todo', draft: null },
    ]
    const groups = groupChaptersByVolume(chapters, { 1: '九世初醒', 2: '宗门风云' })
    expect(groups).toHaveLength(3)

    expect(groups[0]).toMatchObject({
      volumeIndex: 1,
      startChapter: 1,
      endChapter: 100,
      customTitle: '九世初醒',
      totalWords: 10000,
      finalizedCount: 1,
    })
    expect(groups[0].chapters.map(c => c.number)).toEqual([1, 52, 100])

    expect(groups[1]).toMatchObject({
      volumeIndex: 2,
      startChapter: 101,
      endChapter: 200,
      customTitle: '宗门风云',
      totalWords: 3200,
      finalizedCount: 0,
    })

    expect(groups[2]).toMatchObject({
      volumeIndex: 3,
      startChapter: 201,
      endChapter: 300,
      customTitle: '',
      totalWords: 0,
    })
  })

  it('formats Chinese volume ordinals, headings, and compact word stats', () => {
    expect(formatChineseVolumeNumber(1)).toBe('一')
    expect(formatChineseVolumeNumber(10)).toBe('十')
    expect(formatChineseVolumeNumber(12)).toBe('十二')
    expect(formatChineseVolumeNumber(20)).toBe('二十')
    expect(formatVolumeHeading(1, 1, 100, '', zhText)).toBe('第一卷（1–100章）')
    expect(formatVolumeHeading(1, 1, 100, '九世初醒', zhText)).toBe('第一卷·九世初醒')
    expect(formatVolumeHeading(1, 1, 100, '第一卷·自定义', zhText)).toBe('第一卷·自定义')
    expect(formatVolumeHeading(2, 101, 200, 'Sect Storm', enText)).toBe('Vol. 2 · Sect Storm')
    expect(formatVolumeStats(52, 116916, zhText)).toBe('52章 · 11.7万字')
    expect(formatVolumeStats(3, 4500, zhText)).toBe('3章 · 4,500字')
    expect(formatVolumeStats(1, 0, enText)).toBe('1 ch.')
  })
})
