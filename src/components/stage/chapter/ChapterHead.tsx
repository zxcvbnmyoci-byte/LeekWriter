import type { ReactNode } from 'react'
import { chapterLabel } from '../../../shared/chapter-label'
import { getChapterRoleLabels } from '../../../shared/chapter-role'
import { useLocaleStore } from '../../../stores/locale-store'

/** 章节头：紧凑单行章号、标题与右侧版本切换器。沉浸写作时只留标题。 */
export default function ChapterHead({ chapterNumber, role, title, version, focus }: {
  chapterNumber: number
  role?: string
  title: string
  version: ReactNode
  step?: number | null
  focus: boolean
}) {
  const text = useLocaleStore(s => s.text)
  const roleLabels = getChapterRoleLabels(role)
  const roleText = roleLabels ? text(roleLabels.zhCN, roleLabels.enUS) : role
  return (
    <header className="stage-ch-head">
      <div className="stage-ch-titlerow">
        <div className="stage-ch-title-group">
          {!focus && (
            <span className="stage-ch-eyebrow">
              {roleText ? `${chapterLabel(chapterNumber, text)} · ${roleText}` : chapterLabel(chapterNumber, text)}
            </span>
          )}
          <h1 className="stage-ch-title">{title || chapterLabel(chapterNumber, text)}</h1>
        </div>
        {version}
      </div>
    </header>
  )
}

