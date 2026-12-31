import { useMemo, useState } from 'react'
import { ChevronLeft, ChevronRight, ExternalLink, Eye, GitBranch, MoreHorizontal, RefreshCw } from 'lucide-react'
import type { PlotTreeEvent, PlotTreeSourceReference, PlotTreeTrack } from '../../../shared/plot-tree'
import { useLocaleStore } from '../../../stores/locale-store'
import { Button } from '../../ui/Button'
import { EmptyState } from '../../ui/EmptyState'
import { Menu } from '../../ui/Menu'
import { Notice } from '../../ui/Notice'
import { chapterWindow, plotChapters } from './plot-shape'
import type { PlotThreads } from './StagePlot'

type Text = (zh: string, en: string) => string

const WINDOW = 6

function sourceLabel(source: PlotTreeSourceReference, text: Text): string {
  if (source.type === 'blueprint') return text(`第 ${source.chapterNumber} 章蓝图`, `Chapter ${source.chapterNumber} blueprint`)
  if (source.type === 'finalized-chapter') return text(`第 ${source.chapterNumber} 章定稿`, `Chapter ${source.chapterNumber} final`)
  return text('伏笔线索计划', 'Thread plan')
}

interface Selection {
  track: PlotTreeTrack
  event: PlotTreeEvent
}

/**
 * 剧情树：轨道为行、章为列的只读时间轴，一页 6 章。快照由外部 Agent 通过 MCP 读取蓝图、定稿与线索计划后生成，
 * 作者可用它核对故事走向，Agent 可按章查阅对应轨道。
 */
export default function PlotTimeline({ plot, onClear }: { plot: PlotThreads; onClear: () => void }) {
  const text = useLocaleStore(s => s.text)
  const locale = useLocaleStore(s => s.locale)
  const [requestedStart, setRequestedStart] = useState<number | null>(null)
  const [selection, setSelection] = useState<Selection | null>(null)
  const sources = plot.plotSources
  const snapshot = sources?.snapshot ?? null
  const finalized = useMemo(() => new Set(sources?.finalizedChapters.map(chapter => chapter.chapterNumber) ?? []), [sources])
  const titles = useMemo(() => new Map(sources?.blueprints.map(blueprint => [blueprint.chapterNumber, blueprint.title]) ?? []), [sources])
  const currentChapter = Math.max(1, ...finalized)
  const all = useMemo(() => plotChapters(snapshot, currentChapter), [snapshot, currentChapter])
  const { start, maximum, visible } = chapterWindow(all, currentChapter, WINDOW, requestedStart)
  const stale = Boolean(snapshot && sources && snapshot.sourceRevision !== sources.sourceRevision)
  const error = plot.plotError
  const reload = () => void plot.loadPlotTree()

  return (
    <>
      <p className="stage-plot-note">
        <Eye size={14} aria-hidden="true" />
        <span>{text(
          '剧情树按章节展示主线和支线。Agent 写作时可以查阅它，已发生的情节以正文定稿为准。连接 Agent MCP 后，直接告诉 Agent 你想生成或更新哪些情节。',
          'The plot tree shows the main plot and subplots by chapter. Your Agent can consult it when writing. Check past events against finalized chapters. Connect your Agent via MCP and ask it to create or update the tree.',
        )}</span>
      </p>

      <div className="stage-plot-tools">
        {snapshot && all.length > WINDOW && (
          <div className="stage-plot-pager" role="group" aria-label={text('章节分页', 'Chapter pages')}>
            <Button variant="icon" size="sm" aria-label={text('上一组章节', 'Previous chapters')} disabled={start === 0} onClick={() => setRequestedStart(Math.max(0, start - WINDOW))}>
              <ChevronLeft size={14} aria-hidden="true" />
            </Button>
            <span className="stage-plot-range">{text(`第 ${visible[0]}–${visible.at(-1)} 章`, `Ch. ${visible[0]}–${visible.at(-1)}`)}</span>
            <Button variant="icon" size="sm" aria-label={text('下一组章节', 'Next chapters')} disabled={start >= maximum} onClick={() => setRequestedStart(Math.min(maximum, start + WINDOW))}>
              <ChevronRight size={14} aria-hidden="true" />
            </Button>
          </div>
        )}
        {snapshot && (
          <div className="stage-plot-legend" aria-hidden="true">
            <span><i data-state="occurred" />{text('已定稿发生', 'Happened in a final')}</span>
            <span><i data-state="planned" />{text('蓝图计划', 'Planned in the blueprint')}</span>
          </div>
        )}
        <div className="stage-plot-actions">
          {snapshot && (
            <span className="stage-plot-stamp">
              {text(`${new Date(snapshot.generatedAt).toLocaleString(locale, { month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit' })} 整理`, `Built ${new Date(snapshot.generatedAt).toLocaleString(locale, { month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit' })}`)}
              {stale && text(' · 之后资料有更新', ' · sources changed since')}
            </span>
          )}
          <Button variant="secondary" size="sm" onClick={reload}>
            <RefreshCw size={14} aria-hidden="true" />
            {text('刷新', 'Refresh')}
          </Button>
          {snapshot && (
            <Menu
              label={text('剧情树的更多操作', 'More plot tree actions')}
              icon={<MoreHorizontal size={16} aria-hidden="true" />}
              align="end"
              groups={[
                { id: 'danger', tone: 'danger' as const, items: [{ id: 'clear', label: text('清除剧情树…', 'Clear plot tree…'), onSelect: onClear }] },
              ]}
            />
          )}
        </div>
      </div>

      {error && <Notice tone="danger" title={error} />}
      {sources?.storedSnapshotInvalid && (
        <Notice tone="warn" title={text('旧剧情树无法安全显示，已隔离', 'The stored plot tree could not be shown safely')}>
          {text('你的资料没有被修改，请让外部 Agent 通过 MCP 重新生成剧情树。', 'Your sources were not changed. Ask your external Agent to rebuild the plot tree via MCP.')}
        </Notice>
      )}

      {!snapshot ? (
        <EmptyState
          icon={<GitBranch />}
          heading={text('还没有剧情树', 'No plot tree yet')}
          action={null}
        />
      ) : (
        <div className="stage-plot-grid-wrap">
          <table className="stage-plot-grid" aria-label={text('剧情树', 'Plot tree')}>
            <thead>
              <tr>
                <th scope="col" className="stage-plot-corner">{text('轨道', 'Track')}</th>
                {visible.map(chapter => (
                  <th key={chapter} scope="col" className="stage-plot-chapter" data-final={finalized.has(chapter) || undefined}>
                    {text('第 ', 'Chapter ')}<span className="stage-plot-chapter-no">{chapter}</span>{text(' 章', '')}
                    <b>{titles.get(chapter) ?? ''}{finalized.has(chapter) && <small>{text(' · 已定稿', ' · final')}</small>}</b>
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {snapshot.tracks.map(track => (
                <tr key={track.id} data-role={track.role}>
                  <th scope="row" className="stage-plot-lane">
                    <b>{track.role === 'main' ? text('主线', 'Main plot') : text('支线', 'Subplot')}</b>
                    <span>{track.title}</span>
                  </th>
                  {visible.map(chapter => (
                    <td key={chapter} className="stage-plot-cell" data-inside={chapter >= track.startChapter && chapter <= track.endChapter || undefined}>
                      {track.events.filter(event => event.chapterNumber === chapter).map((event, index) => (
                        <button
                          key={`${chapter}:${index}`}
                          type="button"
                          className="stage-plot-event"
                          data-state={event.status}
                          aria-pressed={selection?.event === event}
                          onClick={() => setSelection({ track, event })}
                        >
                          <span className="stage-plot-node" aria-hidden="true" />
                          {event.summary}
                        </button>
                      ))}
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}

      {snapshot && selection && (
        <section className="stage-plot-detail" aria-label={text('事件详情', 'Event details')}>
          <div>
            <div className="stage-plot-meta">
              {selection.track.role === 'main' ? text('主线', 'Main plot') : text('支线', 'Subplot')} · {text(`第 ${selection.event.chapterNumber} 章`, `Chapter ${selection.event.chapterNumber}`)} · {selection.event.status === 'occurred' ? text('已定稿发生', 'Happened in a final') : text('蓝图计划', 'Planned in the blueprint')}
            </div>
            <h3>{selection.event.summary}</h3>
          </div>
          <div className="stage-plot-sources">
            {selection.event.sources.map((source, index) => (
              <Button key={`${source.type}:${index}`} variant="secondary" size="sm" onClick={() => plot.openPlotSource(source)}>
                <ExternalLink size={13} aria-hidden="true" />{text(`打开来源：${sourceLabel(source, text)}`, `Open source: ${sourceLabel(source, text)}`)}
              </Button>
            ))}
          </div>
        </section>
      )}
    </>
  )
}
