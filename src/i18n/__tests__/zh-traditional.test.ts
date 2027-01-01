import { describe, expect, it } from 'vitest'
import { toTraditionalChinese } from '../zh-traditional'
import { zhCN } from '../messages/zh-CN'
import { zhTW } from '../messages/zh-TW'

describe('toTraditionalChinese and zh-TW catalog', () => {
  it('converts UI phrases and writing terms to authentic Traditional Chinese', () => {
    expect(toTraditionalChinese('默认文件夹、软件设置、导入导出、坚果云同步')).toBe('預設資料夾、軟體設定、匯入匯出、堅果雲同步')
    expect(toTraditionalChinese('大纲定稿、章节细纲、正文草稿、对比精选、总字数')).toBe('大綱定稿、章節細綱、正文草稿、對比精選、總字數')
    expect(toTraditionalChinese('只读模式，这里只保留最新草稿，以后再发现问题再修复')).toBe('唯讀模式，這裡只保留最新草稿，以後再發現問題再修復')
    expect(toTraditionalChinese('长发飘飘、头发干燥、皇后在后面')).toBe('長髮飄飄、頭髮乾燥、皇后在後面')
  })

  it('preserves ASCII identifiers, numbers, and interpolation placeholders', () => {
    expect(toTraditionalChinese('调用 leekwriter_save_plot_tree 保存 {count} 条线索')).toBe('調用 leekwriter_save_plot_tree 儲存 {count} 條線索')
  })

  it('provides a complete zh-TW catalog matching every zh-CN key', () => {
    expect(Object.keys(zhTW).sort()).toEqual(Object.keys(zhCN).sort())
    expect(zhTW['app.windowTitle']).toContain('LeekWriter')
    expect(zhTW['error.projectNotOpen']).not.toBe(zhCN['error.projectNotOpen'])
  })
})
