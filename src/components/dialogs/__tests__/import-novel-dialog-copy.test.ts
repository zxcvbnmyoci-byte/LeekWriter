import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { describe, expect, it } from 'vitest'

function source(file: string) {
  return readFileSync(resolve(process.cwd(), file), 'utf8')
}

describe('import novel imitation entry copy', () => {
  it('keeps the reference dialog copy separate from the local TXT import entry', () => {
    const dialog = source('src/components/dialogs/ImportNovelDialog.tsx')
    const library = source('src/components/stage/library/StageLibrary.tsx')

    expect(dialog).toContain('小说拆解与仿写')
    expect(dialog).toContain('结构拆解、文风提取、蓝图反推')
    expect(library).not.toContain('openImportNovel()')
    expect(source('src/components/stage/StageSpine.tsx')).toContain('openImportNovel()')
    expect(source('src/App.tsx')).toContain('<ImportTxtDialog')
  })
})
