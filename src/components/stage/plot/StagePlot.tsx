import { useState } from 'react'
import type { NarrativeThreadView } from '../../../shared/narrative-thread'
import { useLocaleStore } from '../../../stores/locale-store'
import { DangerConfirm } from '../../ui/DangerConfirm'
import PlotThreads from './PlotThreads'
import PlotTimeline from './PlotTimeline'
import { usePlotThreads } from './use-plot-threads'
import { pluralEn } from '../../../shared/plural-en'

export type PlotThreads = ReturnType<typeof usePlotThreads>

type View = 'plot-tree' | 'plans'

interface StagePlotProps {
  projectKey: string
  initialView: View
  viewRequest?: number
}

/**
 * 伏笔 / 剧情树独立视图：根据左侧栏入口分别展示「伏笔」与「剧情树」。
 * 剧情树由外部 Agent 通过 MCP 生成；清除剧情树与删除伏笔都先危险确认。
 */
export default function StagePlot({ projectKey, initialView, viewRequest }: StagePlotProps) {
  const text = useLocaleStore(s => s.text)
  const plot = usePlotThreads(projectKey, { initialView, viewRequest })
  const [clearOpen, setClearOpen] = useState(false)
  const [deleting, setDeleting] = useState<NarrativeThreadView | null>(null)
  const confirmedEvents = deleting?.events.length ?? 0
  const isPlotTree = plot.view === 'plot-tree'

  return (
    <div className="stage-plot-frame">
      <div className="stage-plot">
        <header className="stage-plot-head">
          <div>
            <div className="stage-plot-eyebrow">{text('蓝图大纲', 'Outline & Blueprint')}</div>
            <h1 className="stage-plot-title">
              {isPlotTree ? text('剧情树', 'Plot tree') : text('伏笔安排', 'Foreshadowing')}
            </h1>
          </div>
        </header>

        {isPlotTree
          ? <PlotTimeline plot={plot} onClear={() => setClearOpen(true)} />
          : <PlotThreads plot={plot} onDelete={setDeleting} />}

        <DangerConfirm
          open={clearOpen}
          onOpenChange={setClearOpen}
          title={text('清除剧情树？', 'Clear the plot tree?')}
          consequence={text('会删除当前的剧情树快照。蓝图、定稿和伏笔线索都不受影响。', 'The current plot tree snapshot is removed. The blueprint, finals and threads are kept.')}
          recoverability={text('清除后无法恢复这一份快照，之后可由外部 Agent 通过 MCP 重新生成。', 'This snapshot cannot be restored, and an external Agent can rebuild a new one via MCP at any time.')}
          confirmLabel={text('清除剧情树', 'Clear plot tree')}
          cancelLabel={text('取消', 'Cancel')}
          onConfirm={() => void plot.clearPlotTree()}
        />
        <DangerConfirm
          open={deleting !== null}
          onOpenChange={open => { if (!open) setDeleting(null) }}
          title={text('删除这条线索？', 'Delete this thread?')}
          consequence={text(
            `会删除线索「${deleting?.title ?? ''}」和它已确认的 ${confirmedEvents} 个定稿事件。写作时不再提醒它。`,
            `The thread “${deleting?.title ?? ''}” and its ${confirmedEvents} confirmed ${pluralEn(confirmedEvents, 'event')} are removed. Writing will no longer keep it in mind.`,
          )}
          recoverability={text('删除后无法恢复，只能重新建这条线索。', 'This cannot be undone. You would have to create the thread again.')}
          confirmLabel={text('删除线索', 'Delete thread')}
          cancelLabel={text('取消', 'Cancel')}
          onConfirm={() => { if (deleting) void plot.deletePlan(deleting.id) }}
        />
      </div>
    </div>
  )
}
