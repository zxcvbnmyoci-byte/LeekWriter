import { useEffect } from 'react'
import { createPortal } from 'react-dom'
import { BookOpen, ExternalLink, Sparkles, User, X } from 'lucide-react'
import { formatCharacterRelationships, type CodexEntry } from '../../shared/codex'
import { useCharacterStore } from '../../stores/character-store'
import { useLocaleStore } from '../../stores/locale-store'
import { navigate } from '../../stores/navigation/navigation-intents'
import { openBuiltinEditor } from '../../stores/open-builtin-editor'
import { useThemeStore } from '../../stores/theme-store'
import { leaveSettingsThen } from '../settings/unsaved-settings'

const ROLE_LABELS = {
  protagonist: ['主角', 'Protagonist'],
  supporting: ['配角', 'Supporting'],
  antagonist: ['反派', 'Antagonist'],
  minor: ['龙套', 'Minor'],
} as const

export interface CodexHoverAnchor {
  entry: CodexEntry
  top: number
  left: number
  bottom: number
  pinned: boolean
}

interface CodexHoverCardProps {
  anchor: CodexHoverAnchor | null
  onMouseEnter: () => void
  onMouseLeave: () => void
  onClose: () => void
}

export default function CodexHoverCard({
  anchor,
  onMouseEnter,
  onMouseLeave,
  onClose,
}: CodexHoverCardProps) {
  const text = useLocaleStore(s => s.text)
  const theme = useThemeStore(s => s.resolvedTheme)

  useEffect(() => {
    if (!anchor) return
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose()
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [anchor, onClose])

  if (!anchor) return null

  const { entry } = anchor
  const ch = entry.character
  const st = ch?.currentState
  const relText = formatCharacterRelationships(ch?.relationships)
  const rolePair = ch ? (ROLE_LABELS[ch.role] ?? ROLE_LABELS.supporting) : ROLE_LABELS.supporting

  const cardWidth = 340
  const margin = 12
  const left = Math.max(margin, Math.min(anchor.left, window.innerWidth - cardWidth - margin))
  const preferBelow = anchor.bottom + 260 < window.innerHeight
  const top = preferBelow
    ? Math.min(anchor.bottom + 8, window.innerHeight - 240)
    : Math.max(margin, anchor.top - 240)

  const handleOpenSource = () => {
    onClose()
    if (entry.category === 'character' && ch) {
      const store = useCharacterStore.getState()
      if (ch.characterId) {
        store.setSelectedId(ch.characterId)
      } else {
        store.setSelectedName(ch.name)
      }
      leaveSettingsThen(() => openBuiltinEditor('character-editor', text('人物关系', 'Characters'), 'character'))
    } else {
      navigate({ kind: 'stage', stage: 'setup' })
    }
  }

  return createPortal(
    <div
      role="dialog"
      aria-label={text(`${entry.name} 设定卡片`, `${entry.name} codex card`)}
      className="paper-ink wa-codex-card"
      data-theme={theme}
      style={{ top, left, width: cardWidth }}
      onMouseEnter={onMouseEnter}
      onMouseLeave={onMouseLeave}
    >
      <div className="wa-codex-card-head">
        <div className="wa-codex-card-title-row">
          {entry.category === 'character'
            ? <User size={14} className="wa-codex-card-icon" aria-hidden="true" />
            : <BookOpen size={14} className="wa-codex-card-icon" aria-hidden="true" />}
          <strong className="wa-codex-card-name">{entry.name}</strong>
          {entry.category === 'character' && ch ? (
            <span className="wa-codex-pill" data-cat="character">
              {text(rolePair[0], rolePair[1])}
            </span>
          ) : (
            <span className="wa-codex-pill" data-cat="lore">
              {entry.loreSource ? text(entry.loreSource, 'Lore') : text('设定词条', 'Lore')}
            </span>
          )}
        </div>
        <button
          type="button"
          className="wa-codex-close"
          aria-label={text('关闭设定卡片', 'Close codex card')}
          onClick={onClose}
        >
          <X size={13} aria-hidden="true" />
        </button>
      </div>

      {entry.category === 'character' && ch ? (
        <div className="wa-codex-card-body">
          {st && (st.powerLevel || st.location || st.physicalState || st.mentalState || st.keyItems || st.recentEvents) && (
            <div className="wa-codex-state-box">
              <div className="wa-codex-state-head">
                <Sparkles size={11} aria-hidden="true" />
                <span>
                  {st.updatedAtChapter > 0
                    ? text(`当前状态（第 ${st.updatedAtChapter} 章更新）`, `Current state (Ch. ${st.updatedAtChapter})`)
                    : text('当前状态', 'Current state')}
                </span>
              </div>
              {st.powerLevel && <p className="wa-codex-line"><span>{text('境界/实力：', 'Power: ')}</span>{st.powerLevel}</p>}
              {st.location && <p className="wa-codex-line"><span>{text('所在位置：', 'Location: ')}</span>{st.location}</p>}
              {(st.physicalState || st.mentalState) && (
                <p className="wa-codex-line">
                  <span>{text('身心状态：', 'Condition: ')}</span>
                  {[st.physicalState, st.mentalState].filter(Boolean).join(' · ')}
                </p>
              )}
              {st.keyItems && <p className="wa-codex-line"><span>{text('随身物品：', 'Items: ')}</span>{st.keyItems}</p>}
              {st.recentEvents && <p className="wa-codex-line"><span>{text('近期动态：', 'Recent: ')}</span>{st.recentEvents}</p>}
            </div>
          )}

          {ch.personality && <p className="wa-codex-line"><span>{text('性格：', 'Personality: ')}</span>{ch.personality}</p>}
          {ch.appearance && <p className="wa-codex-line"><span>{text('外貌：', 'Appearance: ')}</span>{ch.appearance}</p>}
          {ch.abilities && <p className="wa-codex-line"><span>{text('能力：', 'Abilities: ')}</span>{ch.abilities}</p>}
          {relText && <p className="wa-codex-line"><span>{text('关系：', 'Relations: ')}</span>{relText}</p>}
          {!ch.personality && !ch.appearance && !ch.abilities && !relText && !st && (
            <p className="wa-codex-empty">{text('尚未填写角色详情，可前往角色名单补充。', 'No character details yet.')}</p>
          )}
        </div>
      ) : (
        <div className="wa-codex-card-body">
          <p className="wa-codex-line">{entry.summary || text('暂无详细说明。', 'No summary available.')}</p>
        </div>
      )}

      <div className="wa-codex-card-foot">
        <button type="button" className="wa-codex-link" onClick={handleOpenSource}>
          <ExternalLink size={12} aria-hidden="true" />
          {entry.category === 'character'
            ? text('前往角色名单编辑', 'Open in Cast')
            : text('前往作品设定查看', 'Open in Book Setup')}
        </button>
      </div>
    </div>,
    document.body,
  )
}
