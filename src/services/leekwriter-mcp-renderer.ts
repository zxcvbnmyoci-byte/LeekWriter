import type { LeekWriterMcpChange, ProjectSessionContext } from '../shared/ipc-channels'
import { globalEventBus, type EventPayloadMap } from '../shared/event-bus'
import { projectSessionContextFromProject, sameProjectSessionContext } from '../shared/project-session-context'
import { characterAvatarChanges } from '../stores/character-store'
import { useEditorStore } from '../stores/editor-store'
import { useLayoutStore, type SettingsSection } from '../stores/layout-store'
import { useLocaleStore } from '../stores/locale-store'
import { openBuiltinEditor } from '../stores/open-builtin-editor'
import { navigate } from '../stores/navigation/navigation-intents'
import { useProjectStore } from '../stores/project-store'
import { leaveSettingsThen, openProjectFolder } from '../components/settings/unsaved-settings'
import { ipc } from './ipc-client'

function isCurrent(session: ProjectSessionContext) {
  return sameProjectSessionContext(session, projectSessionContextFromProject(useProjectStore.getState().currentProject))
}

const settings = {
  skills: 'skills', backup: 'backup', nutstore: 'nutstore', appearance: 'appearance', mcp: 'leekwriter-mcp', about: 'about',
} satisfies Record<string, SettingsSection>

function openView({ view, chapterNumber, projectSession }: Extract<LeekWriterMcpChange, { resource: 'view' }>) {
  switch (view) {
    case 'setup': case 'architecture': case 'blueprint': case 'manuscript':
      navigate({ kind: 'stage', stage: view })
      return
    case 'plot': case 'knowledge': case 'history':
      navigate({ kind: 'resource', page: view })
      return
    case 'chapter':
      if (chapterNumber !== undefined) navigate({ kind: 'chapter', chapterNumber })
      return
    case 'run': case 'diagnostics':
      navigate({ kind: 'settings', section: 'leekwriter-mcp' })
      return
    case 'open-book':
      openProjectFolder()
      return
    case 'library': case 'export': case 'import': case 'new-book': case 'trash': case 'threads': case 'characters':
      leaveSettingsThen(() => {
        if (projectSession && !isCurrent(projectSession)) return
        const layout = useLayoutStore.getState()
        if (view === 'library') layout.setSidebarView('home')
        if (view === 'export') layout.openExport()
        if (view === 'import') layout.openImportNovel()
        if (view === 'new-book') layout.openNewProject()
        if (view === 'trash' && projectSession) globalEventBus.emit('OPEN_CHAPTER_TRASH', { projectSession })
        if (view === 'characters' || view === 'threads') {
          const text = useLocaleStore.getState().text
          layout.setSidebarView('project')
          if (view === 'characters') openBuiltinEditor('character-editor', text('人物关系', 'Characters'), 'character')
          else openBuiltinEditor('narrative-thread-editor', text('伏笔安排', 'Foreshadowing'), 'narrative-thread', 'plans')
        }
      })
      return
    default: {
      const section = (settings as Record<string, SettingsSection | undefined>)[view]
      if (section) navigate({ kind: 'settings', section })
    }
  }
}

async function syncDraftTabs(projectSession: ProjectSessionContext, draftId: number) {
  if (!useEditorStore.getState().tabs.some(tab => tab.draftId === draftId && tab.projectKey === projectSession.projectPath && !tab.dirty)) return
  const draft = await ipc.invokeWithProjectSession(projectSession, 'db:draft-get-full', draftId, projectSession.projectPath)
  if (!draft || !isCurrent(projectSession)) return
  useEditorStore.setState(({ tabs }) => ({
    tabs: tabs.map(tab => {
      if (tab.dirty || tab.projectKey !== projectSession.projectPath || tab.draftId !== draftId) return tab
      return {
        ...tab, content: draft.content, savedContent: draft.content, draftStatus: draft.status,
        contentRevision: (tab.contentRevision ?? 0) + (tab.content === draft.content ? 0 : 1),
      }
    }),
  }))
}

export function handleLeekWriterMcpChange(change: LeekWriterMcpChange) {
  if (change.resource === 'writing' || change.resource === 'activity') return
  const { projectSession, resource } = change
  if (resource === 'view') {
    if (!projectSession || isCurrent(projectSession)) openView(change)
    return
  }
  if (resource === 'image') {
    if (!change.characterId) void useProjectStore.getState().loadRecentProjects()
    else if (isCurrent(projectSession)) characterAvatarChanges.dispatchEvent(new CustomEvent('changed', {
      detail: { context: projectSession, characterId: change.characterId },
    }))
    return
  }
  if (!isCurrent(projectSession)) return
  const { projectPath } = projectSession
  if (resource === 'outline' && change.config) {
    useProjectStore.getState().publishSavedNovelConfig(change.config, projectSession, 'unsaved-edits')
  }
  if (resource === 'outline' || resource === 'premise' || resource === 'worldbuilding') {
    globalEventBus.emit('ARCH_FILE_UPDATED', {
      fileName: resource === 'outline' ? 'synopsis.md' : `${resource}.md`,
      projectSession, projectPath, runId: 'leekwriter-mcp',
    })
    return
  }
  if (resource === 'setup') {
    useProjectStore.getState().publishSavedNovelConfig(change.config, projectSession, 'unsaved-edits')
  }
  if (resource === 'drafts' && change.draftId !== undefined) {
    void syncDraftTabs(projectSession, change.draftId).catch(() => {})
  }
  const refresh: EventPayloadMap['REFRESH_RESOURCE']['resources'][number] = resource === 'characters' ? 'characterCards'
    : resource === 'knowledge' ? 'fileTree' : resource
  globalEventBus.emit('REFRESH_RESOURCE', { resources: [refresh], projectSession, projectPath })
}
