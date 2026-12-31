import type { CustomWordRule } from '../stores/writer-assistant-store'

export interface FormatOptions {
  /** 段首全角两格缩进 */
  indent?: boolean
  /** 段落间空一行 */
  blankLineBetweenParagraphs?: boolean
  /** 标点规范化（... -> ……, -- -> ——, 英文标点转中文） */
  normalizePunctuation?: boolean
}

/**
 * 作家助手「一键排版」：
 * - 清理段首尾多余空格与连续空行
 * - 可选规范化标点（省略号、破折号、中英文混用标点、成对弯引号）
 * - 可选段首统一全角两格缩进（两个全角空格）与段落间距
 */
export function formatChapterProse(raw: string, options: FormatOptions = {}): string {
  const {
    indent = true,
    blankLineBetweenParagraphs = true,
    normalizePunctuation = true,
  } = options

  const lines = raw.replace(/\r\n?/g, '\n').split('\n')
  const paragraphs: string[] = []

  for (const line of lines) {
    let text = line.replace(/^[\s\u3000]+|[\s\u3000]+$/g, '')
    if (!text) continue

    if (normalizePunctuation) {
      text = text
        .replace(/\.{3,}/g, '……')
        .replace(/。{2,}/g, '……')
        .replace(/-{2,}/g, '——')
        // 中文字符旁的英文标点转为中文全角标点
        .replace(/([\u4e00-\u9fff]),/g, '$1，')
        .replace(/([\u4e00-\u9fff])\?/g, '$1？')
        .replace(/([\u4e00-\u9fff])!/g, '$1！')
        .replace(/([\u4e00-\u9fff]):/g, '$1：')
        .replace(/([\u4e00-\u9fff]);/g, '$1；')
        // 成对英文直引号转为中文弯引号
        .replace(/"([^"\n]+)"/g, '“$1”')
    }

    if (indent && !text.startsWith('#') && !text.startsWith('>')) {
      text = `\u3000\u3000${text}`
    }

    paragraphs.push(text)
  }

  return paragraphs.join(blankLineBetweenParagraphs ? '\n\n' : '\n')
}

// ─── 离线随机取名器（作家助手经典工具） ─────────────────────────────────────

export type NameCategory =
  | 'gufeng-male'
  | 'gufeng-female'
  | 'modern-male'
  | 'modern-female'
  | 'western'
  | 'place'
  | 'sect'
  | 'skill'

const CN_SURNAMES = [
  '林', '苏', '顾', '沈', '陆', '叶', '萧', '楚', '白', '江',
  '周', '陈', '谢', '温', '季', '裴', '谢', '秦', '顾', '慕容',
  '南宫', '上官', '司徒', '洛', '晏', '容', '傅', '程', '宋', '许',
  '唐', '燕', '凌', '凤', '墨', '夜', '云', '风', '寒', '宁',
]

const GUFENG_MALE_1 = ['清', '墨', '玄', '景', '云', '尘', '渊', '寒', '星', '苍', '无', '长', '青', '昭', '明', '归', '修', '临', '沧', '砚']
const GUFENG_MALE_2 = ['风', '渊', '尘', '羽', '辞', '舟', '珩', '远', '夜', '川', '烬', '白', '安', '澜', '言', '书', '衍', '霄', '泽', '歌']

const GUFENG_FEMALE_1 = ['清', '婉', '若', '云', '青', '微', '初', '知', '月', '雪', '锦', '落', '念', '疏', '泠', '素', '霜', '星', '语', '浅']
const GUFENG_FEMALE_2 = ['禾', '音', '瑶', '雪', '宁', '晚', '月', '璃', '霜', '烟', '辞', '柔', '灵', '汐', '影', '溪', '栀', '凝', '棠', '鸢']

const MODERN_MALE_1 = ['子', '宇', '泽', '嘉', '浩', '明', '景', '思', '奕', '晨', '知', '时', '叙', '安', '川', '砚', '承', '言', '亦', '文']
const MODERN_MALE_2 = ['辰', '然', '轩', '阳', '远', '川', '白', '舟', '宇', '城', '安', '行', '知', '谦', '扬', '宁', '哲', '恒', '深', '声']

const MODERN_FEMALE_1 = ['知', '安', '清', '夏', '林', '晚', '星', '语', '书', '念', '初', '沐', '舒', '温', '简', '苏', '微', '乔', '南', '许']
const MODERN_FEMALE_2 = ['夏', '宁', '禾', '然', '微', '悦', '澄', '溪', '知', '安', '晴', '染', '梨', '浅', '汐', '月', '眠', '乔', '词', '音']

const WESTERN_FIRST = ['艾伦', '莱恩', '塞巴斯蒂安', '维克多', '卢卡斯', '伊莱', '奥利弗', '诺亚', '加百列', '西奥多', '艾琳', '薇薇安', '莉莉丝', '伊莎贝拉', '克莱尔', '奥萝拉', '塞西莉亚', '芙蕾雅', '希尔维亚', '温妮']
const WESTERN_LAST = ['克劳德', '霍华德', '阿什顿', '黑羽', '银月', '兰开斯特', '斯特林', '布莱克', '温莎', '瓦伦丁', '洛克', '莫里亚蒂', '艾尔文', '法尔肯', '格兰特', '霜语']

const PLACE_PREFIX = ['青云', '落霞', '沧澜', '北冥', '南荒', '白玉', '归墟', '临安', '望舒', '天枢', '赤炎', '幽冥', '长宁', '太初', '云梦', '霜降', '千机', '孤鸿']
const PLACE_SUFFIX = ['城', '山', '谷', '渊', '州', '关', '镇', '岛', '泽', '峰', '原', '海', '阁', '崖', '渡', '境']

const SECT_PREFIX = ['太虚', '青莲', '天剑', '玄冥', '万法', '凌霄', '碧落', '紫微', '无极', '星河', '扶摇', '赤霄', '幽兰', '问心', '归元', '九霄']
const SECT_SUFFIX = ['宗', '门', '宫', '阁', '殿', '教', '庄', '谷', '书院', '盟', '楼', '司']

const SKILL_PREFIX = ['青莲', '九天', '太初', '星河', '沧海', '踏雪', '惊鸿', '破军', '无相', '紫电', '焚天', '寒霜', '万剑', '流光', '镇狱', '扶摇']
const SKILL_SUFFIX = ['剑诀', '心经', '步', '掌', '指', '拳', '枪法', '刀意', '阵', '真解', '秘录', '神通', '一剑', '九式']

function pick<T>(arr: readonly T[]): T {
  return arr[Math.floor(Math.random() * arr.length)]
}

export function generateOfflineNames(category: NameCategory, count = 12, fixedSurname = ''): string[] {
  const results = new Set<string>()
  const surname = fixedSurname.trim()
  let guard = 0

  while (results.size < count && guard < count * 10) {
    guard++
    let name = ''
    switch (category) {
      case 'gufeng-male': {
        const s = surname || pick(CN_SURNAMES)
        const single = Math.random() < 0.25
        name = single ? `${s}${pick(GUFENG_MALE_2)}` : `${s}${pick(GUFENG_MALE_1)}${pick(GUFENG_MALE_2)}`
        break
      }
      case 'gufeng-female': {
        const s = surname || pick(CN_SURNAMES)
        const single = Math.random() < 0.22
        name = single ? `${s}${pick(GUFENG_FEMALE_2)}` : `${s}${pick(GUFENG_FEMALE_1)}${pick(GUFENG_FEMALE_2)}`
        break
      }
      case 'modern-male': {
        const s = surname || pick(CN_SURNAMES.filter(x => x.length === 1))
        name = Math.random() < 0.2 ? `${s}${pick(MODERN_MALE_2)}` : `${s}${pick(MODERN_MALE_1)}${pick(MODERN_MALE_2)}`
        break
      }
      case 'modern-female': {
        const s = surname || pick(CN_SURNAMES.filter(x => x.length === 1))
        name = Math.random() < 0.2 ? `${s}${pick(MODERN_FEMALE_2)}` : `${s}${pick(MODERN_FEMALE_1)}${pick(MODERN_FEMALE_2)}`
        break
      }
      case 'western': {
        name = surname ? `${pick(WESTERN_FIRST)}·${surname}` : `${pick(WESTERN_FIRST)}·${pick(WESTERN_LAST)}`
        break
      }
      case 'place': {
        name = `${surname || pick(PLACE_PREFIX)}${pick(PLACE_SUFFIX)}`
        break
      }
      case 'sect': {
        name = `${surname || pick(SECT_PREFIX)}${pick(SECT_SUFFIX)}`
        break
      }
      case 'skill': {
        name = `${surname || pick(SKILL_PREFIX)}${pick(SKILL_SUFFIX)}`
        break
      }
    }
    if (name) results.add(name)
  }

  return [...results]
}

// ─── 本地违禁词 / 错别字 / 口癖词扫描 ───────────────────────────────────────

export interface WordScanMatch {
  ruleId: string
  word: string
  replacement: string
  note: string
  count: number
  sampleSnippet: string
}

export function scanProseWithRules(content: string, rules: readonly CustomWordRule[]): WordScanMatch[] {
  if (!content.trim()) return []
  const matches: WordScanMatch[] = []

  for (const rule of rules) {
    const keyword = rule.word.trim()
    if (!keyword) continue
    let idx = content.indexOf(keyword)
    if (idx === -1) continue

    let count = 0
    const firstIdx = idx
    while (idx !== -1) {
      count++
      idx = content.indexOf(keyword, idx + keyword.length)
    }

    const start = Math.max(0, firstIdx - 12)
    const end = Math.min(content.length, firstIdx + keyword.length + 12)
    const snippet = content.slice(start, end).replace(/\s+/g, ' ')

    matches.push({
      ruleId: rule.id,
      word: keyword,
      replacement: rule.replacement,
      note: rule.note || '命中词条',
      count,
      sampleSnippet: `${start > 0 ? '…' : ''}${snippet}${end < content.length ? '…' : ''}`,
    })
  }

  return matches.sort((a, b) => b.count - a.count)
}
