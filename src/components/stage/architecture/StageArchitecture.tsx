import { useEffect, useState } from 'react'
import { readCoreContent } from '../../../services/resource-protocol'
import { useLocaleStore } from '../../../stores/locale-store'
import { useProjectStore } from '../../../stores/project-store'
import { captureProjectSession, isProjectSessionCurrent, isProjectSessionPath } from '../../project-session-gate'
import { refreshStageWork } from '../use-stage-work'
import CreativeVariantsWorkbench from '../../writer/CreativeVariantsWorkbench'

/**
 * 故事架构与大纲阶段：专注「大纲定稿 + 大纲 1–4」对比精选与定稿。
 * 故事前提与世界观详设已统一合并至「作品设定」，角色名单在左侧「大纲蓝图 → 角色名单与关系」。
 */
export default function StageArchitecture({ projectKey }: { projectKey: string }) {
  const text = useLocaleStore(s => s.text)
  const sessionLease = useProjectStore(s => s.currentProject?.sessionLease)
  const [seedSynopsis, setSeedSynopsis] = useState('')

  useEffect(() => {
    let alive = true
    const session = captureProjectSession(useProjectStore.getState().currentProject)
    if (!session || !isProjectSessionPath(session, projectKey)) return () => { alive = false }
    void readCoreContent('ai-novel://core/synopsis', session).then(content => {
      if (alive && isProjectSessionCurrent(session)) setSeedSynopsis(content)
    }).catch(() => {})
    return () => { alive = false }
  }, [projectKey, sessionLease])

  return (
    <div className="arch-page">
      <div className="arch-inner">
        <header className="arch-header">
          <p className="arch-eyebrow">{text('蓝图大纲', 'Story plan')}</p>
          <h1 className="arch-title">{text('大纲构架', 'Outline structure')}</h1>
          <p className="arch-lede">{text('可以直接写正文，随时回来补大纲。你和 Agent 最多可以保留四套备选方案。', 'Start writing whenever you like. You and your Agent can keep up to four outline options here.')}</p>
        </header>

        <CreativeVariantsWorkbench
          kind="outline"
          scopeKey="book"
          projectKey={projectKey}
          initialSeedContent={seedSynopsis}
          rows={15}
          onFinalized={() => { void refreshStageWork(text) }}
        />
      </div>
    </div>
  )
}
