import { hasUnsavedSettings } from '../components/settings/unsaved-settings'
import { create } from 'zustand'
import type { WritingLock } from '../shared/ipc-channels'
import { sameProjectPathKey } from '../shared/project-session-context'
import { ipc } from './ipc-client'
import { useProjectStore } from '../stores/project-store'
import { countUnsavedEditorItemsForProject } from '../stores/editor-unsaved'
import { useEditorStore } from '../stores/editor-store'
import { useNotebook } from './writer-notes'
import { useLayoutStore } from '../stores/layout-store'
import { useWorkflowStore } from '../stores/workflow-store'
import { useStageStore } from '../stores/navigation/stage-store'
import { useLocaleStore } from '../stores/locale-store'
import { toast } from '../components/ui/Toast'

export const useWriting = create<{ lock: WritingLock | null }>(() => ({ lock: null }))

export async function receiveWriting(lock: WritingLock | null) {
  const previous = useWriting.getState().lock
  useWriting.setState({ lock })
  const text = useLocaleStore.getState().text
  if (!lock) {
    if (previous && !previous.preparing) toast.success(text('作品已解锁，可从书房打开', 'Book unlocked. Open it from the library.'))
    return
  }
  if (!lock.preparing || previous?.id === lock.id) return
  let accepted = false
  try {
    const { currentProject, closeProject, loading } = useProjectStore.getState()
    if (!currentProject || !sameProjectPathKey(currentProject.path, lock.path) || loading) return
    const { tabs, draftLedgers } = useEditorStore.getState()
    if (hasUnsavedSettings() || useNotebook.getState().saving || document.querySelector('[data-note-pending]') || countUnsavedEditorItemsForProject(tabs, draftLedgers, lock.path) > 0
        || useWorkflowStore.getState().activeRuns.some(run => sameProjectPathKey(run.projectPath, lock.path))
        || document.querySelector('[role="dialog"], dialog[open]')) {
      toast.info(text('请先保存修改、关闭对话框并结束当前任务，再让 Agent 开始写作。', 'Save changes, close dialogs and finish active tasks before handing off.'))
      return
    }
    accepted = await closeProject()
    if (accepted) {
      useStageStore.setState({ focus: false, palette: null, sheet: null })
      useLayoutStore.getState().setSidebarView('home')
    }
  } finally {
    await ipc.invoke('leekwriter-mcp:ack', lock.id, accepted)
  }
}
