import { Flame, Target, Sparkles, CalendarDays } from 'lucide-react'
import { computeWritingStreak, todayDateKey, useWriterAssistantStore } from '../../stores/writer-assistant-store'
import { useLocaleStore } from '../../stores/locale-store'
import { pluralEn } from '../../shared/plural-en'

export default function WriterStatsBanner() {
  const text = useLocaleStore(s => s.text)
  const dailyStats = useWriterAssistantStore(s => s.dailyStats)
  const dailyGoal = useWriterAssistantStore(s => s.dailyGoal)
  const setNameGenOpen = useWriterAssistantStore(s => s.setNameGenOpen)

  const todayKey = todayDateKey()
  const todayWords = dailyStats[todayKey]?.words ?? 0
  const streak = computeWritingStreak(dailyStats)
  const totalWords = Object.values(dailyStats).reduce((sum, item) => sum + (item.words || 0), 0)
  const progress = Math.min(100, Math.round((todayWords / Math.max(1, dailyGoal)) * 100))

  // 近 7 天统计
  const weekWords = Array.from({ length: 7 }, (_, i) => {
    const d = new Date()
    d.setDate(d.getDate() - i)
    return dailyStats[todayDateKey(d)]?.words ?? 0
  }).reduce((a, b) => a + b, 0)

  return (
    <section className="wa-dashboard" aria-label={text('今日码字统计', 'Today writing stats')}>
      <div className="wa-stat-box">
        <span className="wa-stat-label">{text('今日码字', 'Written today')}</span>
        <span className="wa-stat-value wa-stat-value--accent">{todayWords.toLocaleString()}</span>
        <div className="wa-progress-bar">
          <div className="wa-progress-fill" style={{ width: `${progress}%` }} />
        </div>
        <span className="wa-stat-sub">
          <Target size={11} style={{ display: 'inline', verticalAlign: '-1px', marginRight: 3 }} />
          {text(`日目标 ${dailyGoal.toLocaleString()} 字 (${progress}%)`, `Goal ${dailyGoal.toLocaleString()} (${progress}%)`)}
        </span>
      </div>

      <div className="wa-stat-box">
        <span className="wa-stat-label">{text('连续码字打卡', 'Writing streak')}</span>
        <span className="wa-stat-value">
          {streak} <small style={{ fontSize: 13, fontWeight: 500 }}>{text('天', 'days')}</small>
        </span>
        <span className="wa-stat-sub">
          <Flame size={11} style={{ display: 'inline', verticalAlign: '-1px', marginRight: 3 }} />
          {streak > 0 ? text('保持手感，继续更新！', 'Keep the momentum!') : text('今天写下第一段吧', 'Write your first paragraph today')}
        </span>
      </div>

      <div className="wa-stat-box">
        <span className="wa-stat-label">{text('近 7 日 / 累计码字', '7-day / Total')}</span>
        <span className="wa-stat-value">{weekWords.toLocaleString()}</span>
        <span className="wa-stat-sub">
          <CalendarDays size={11} style={{ display: 'inline', verticalAlign: '-1px', marginRight: 3 }} />
          {text(`本机累计 ${totalWords.toLocaleString()} 字`, `Total ${totalWords.toLocaleString()} ${pluralEn(totalWords, 'word')}`)}
        </span>
      </div>

      <div className="wa-stat-box" style={{ justifyContent: 'space-between' }}>
        <span className="wa-stat-label">{text('作家离线工具', 'Offline tools')}</span>
        <button
          type="button"
          className="wa-editor-bar-btn"
          style={{ height: 34, justifyContent: 'center' }}
          onClick={() => setNameGenOpen(true)}
        >
          <Sparkles size={14} aria-hidden />
          {text('随机取名器', 'Name Generator')}
        </button>
        <span className="wa-stat-sub">{text('离线可用', 'Available offline')}</span>
      </div>
    </section>
  )
}
