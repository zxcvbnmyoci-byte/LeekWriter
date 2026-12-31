import { useEffect, useRef } from 'react'
import { globalEventBus } from '../../../shared/event-bus'
import { useCharacterStore } from '../../../stores/character-store'
import { useLocaleStore } from '../../../stores/locale-store'
import { isProjectSessionCurrent, isProjectSessionPath } from '../../project-session-gate'
import { refreshStageWork } from '../use-stage-work'
import CharacterProfile from './CharacterProfile'
import CharacterRoster from './CharacterRoster'

/** 名单保存、删除后修订号前进；同步刷新阶段摘要。 */
function useRefreshSpineOnRosterChange(): void {
  const revision = useCharacterStore(s => s.rosterRevision)
  const seen = useRef(revision)
  useEffect(() => {
    if (revision === null || revision === seen.current) return
    seen.current = revision
    void refreshStageWork(useLocaleStore.getState().text)
  }, [revision])
}

/** 角色名单：左侧名单，右侧档案、当前状态与关系图谱。支持作者手动维护，并实时响应外部 Agent 通过 MCP 更新人物状态。 */
export default function StageCharacters({ projectKey }: { projectKey: string }) {
  const text = useLocaleStore(s => s.text)
  useRefreshSpineOnRosterChange()
  useEffect(() => globalEventBus.on('REFRESH_RESOURCE', ({ projectSession, resources }) => {
    if (!isProjectSessionCurrent(projectSession) || !isProjectSessionPath(projectSession, projectKey)) return
    if (!resources.some(resource => resource === 'characterCards' || resource === 'all')) return
    void useCharacterStore.getState().load(projectKey, projectSession)
  }), [projectKey])

  return (
    <div className="cast-page" role="region" aria-label={text('角色名单', 'Cast')}>
      <div className="cast-body">
        <CharacterRoster projectKey={projectKey} />
        <CharacterProfile projectKey={projectKey} />
      </div>
    </div>
  )
}
