import { describe, expect, it } from 'vitest'
import {
  buildCodexEntries,
  collectMentionedCodex,
  extractAliasesFromName,
  findCodexMatches,
  formatCharacterRelationships,
  formatCodexSummaryMarkdown,
} from '../codex'

describe('codex (character & lore detection + MCP summary)', () => {
  it('extracts parenthesized aliases cleanly', () => {
    expect(extractAliasesFromName('曾泰来（曾二牛）')).toEqual(['曾泰来（曾二牛）', '曾泰来', '曾二牛'])
    expect(extractAliasesFromName('老葛(葛三针)')).toEqual(['老葛(葛三针)', '老葛', '葛三针'])
  })

  it('detects characters and world lore without overlap (longest-first)', () => {
    const entries = buildCodexEntries(
      [
        {
          characterId: 'c1',
          name: '楚天生',
          role: 'protagonist',
          personality: '沉稳果断',
          currentState: {
            location: '青霖镇',
            powerLevel: '炼气三层',
            physicalState: '完好',
            mentalState: '警觉',
            keyItems: '往生鉴',
            recentEvents: '初获灵根',
            updatedAtChapter: 12,
          },
        },
        {
          characterId: 'c2',
          name: '曾泰来（曾二牛）',
          role: 'supporting',
          personality: '憨厚重义',
        },
      ],
      {
        worldbuilding: '- 一宗：玄真宗（齐国第一大宗，掌门天虚真人退位静修）\n- 核心法宝：“往生鉴”可携记忆轮回九世。',
      },
    )

    const prose = '楚天生收起往生鉴，拉住曾二牛低声道：“明日便去玄真宗拜师。”曾泰来点头。'
    const matches = findCodexMatches(prose, entries)
    expect(matches.map(m => m.term)).toEqual(['楚天生', '往生鉴', '曾二牛', '玄真宗', '曾泰来'])

    const mentions = collectMentionedCodex(prose, entries)
    expect(mentions.map(m => [m.entry.name, m.count])).toEqual([
      ['曾泰来（曾二牛）', 2],
      ['楚天生', 1],
      ['往生鉴', 1],
      ['玄真宗', 1],
    ])

    const md = formatCodexSummaryMarkdown(12, mentions)
    expect(md).toContain('# 第 12 章涉及设定摘要（Codex）')
    expect(md).toContain('炼气三层')
    expect(md).toContain('青霖镇')
    expect(md).toContain('玄真宗')
    expect(md).toContain('往生鉴')
  })

  it('formats JSON character relationship arrays into readable text', () => {
    const raw = JSON.stringify([
      { targetName: '严老', relation: '师徒', description: '授艺之恩' },
    ])
    expect(formatCharacterRelationships(raw)).toBe('严老 · 师徒 · 授艺之恩')
  })
})
