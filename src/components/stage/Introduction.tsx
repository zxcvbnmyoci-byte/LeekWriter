import { useState } from 'react'
import { BookOpen } from 'lucide-react'
import { ipc } from '../../services/ipc-client'
import type { ProjectData } from '../../shared/ipc-channels'
import { useLocaleStore } from '../../stores/locale-store'
import { useProjectStore } from '../../stores/project-store'
import { captureProjectSession, isProjectSessionCurrent } from '../project-session-gate'
import { Button } from '../ui/Button'
import { toast } from '../ui/Toast'
import { InkDialog } from './InkDialog'

/** 导言属于整部作品，不参加章节计数、定稿或下一章计算。 */
export default function Introduction({ book, content }: { book: ProjectData; content: string }) {
  const text = useLocaleStore(s => s.text)
  const [draft, setDraft] = useState<string | null>(null)
  const [saving, setSaving] = useState(false)
  const label = text('导言', 'Introduction')
  const save = async () => {
    const session = captureProjectSession(book)
    if (!session || draft === null || saving || !isProjectSessionCurrent(session)) return
    setSaving(true)
    try {
      const result = await ipc.invokeWithProjectSession(session, 'db:book-extra-save', 'introduction', { content: draft }, session.projectPath)
      if (!result.success) throw new Error('INTRODUCTION_SAVE_FAILED')
      const current = useProjectStore.getState().currentProject
      if (!current || !isProjectSessionCurrent(session)) return
      useProjectStore.setState({ currentProject: {
        ...current, bookExtras: { ...current.bookExtras, introduction: { content: draft } },
      } })
      setDraft(null)
    } catch {
      toast.error(text('导言保存失败，请重试。', 'Could not save the introduction. Please retry.'))
    } finally {
      setSaving(false)
    }
  }

  return (
    <>
      <button type="button" className="wa-chapter-item" onClick={() => setDraft(content)}>
        <BookOpen size={15} aria-hidden="true" className="wa-chapter-num" />
        <span className="wa-chapter-title">{label}</span>
      </button>
      {draft !== null && (
        <InkDialog open title={label} keepOnOutsideClick
          onOpenChange={open => { if (!open && !saving && draft === content) setDraft(null) }}
          footer={<>
            <Button variant="secondary" disabled={saving} onClick={() => setDraft(null)}>
              {draft === content ? text('关闭', 'Close') : text('放弃修改', 'Discard changes')}
            </Button>
            <Button variant="primary" disabled={saving || draft === content} onClick={() => void save()}>
              {text('保存', 'Save')}
            </Button>
          </>}
        >
          <textarea className="pi-input wa-introduction" rows={14} aria-label={label} value={draft}
            readOnly={saving} onChange={e => setDraft(e.target.value)} />
        </InkDialog>
      )}
    </>
  )
}
