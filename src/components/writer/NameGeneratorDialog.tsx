import { useState } from 'react'
import { Copy, RefreshCw, Star, ArrowDownToLine } from 'lucide-react'
import { generateOfflineNames, type NameCategory } from '../../services/writer-tools'
import { getActiveEditorBridge, useWriterAssistantStore } from '../../stores/writer-assistant-store'
import { useLocaleStore } from '../../stores/locale-store'
import { InkDialog } from '../stage/InkDialog'
import { Button } from '../ui/Button'
import { toast } from '../ui/Toast'

const CATEGORIES: readonly { id: NameCategory; zh: string; en: string }[] = [
  { id: 'gufeng-male', zh: '古风男名', en: 'Classical (M)' },
  { id: 'gufeng-female', zh: '古风女名', en: 'Classical (F)' },
  { id: 'modern-male', zh: '现代男名', en: 'Modern (M)' },
  { id: 'modern-female', zh: '现代女名', en: 'Modern (F)' },
  { id: 'western', zh: '西幻人名', en: 'Western' },
  { id: 'place', zh: '地名山川', en: 'Places' },
  { id: 'sect', zh: '宗门势力', en: 'Sects' },
  { id: 'skill', zh: '功法招式', en: 'Skills' },
]

export default function NameGeneratorDialog() {
  const text = useLocaleStore(s => s.text)
  const open = useWriterAssistantStore(s => s.nameGenOpen)
  const setOpen = useWriterAssistantStore(s => s.setNameGenOpen)
  const favorites = useWriterAssistantStore(s => s.favoriteNames)
  const toggleFavorite = useWriterAssistantStore(s => s.toggleFavoriteName)

  const [category, setCategory] = useState<NameCategory>('gufeng-male')
  const [surname, setSurname] = useState('')
  const [names, setNames] = useState<string[]>(() => generateOfflineNames('gufeng-male', 12))

  const regenerate = (nextCat = category, nextSurname = surname) => {
    setNames(generateOfflineNames(nextCat, 12, nextSurname))
  }

  const handleCopy = (name: string) => {
    void navigator.clipboard.writeText(name)
      .then(() => toast.success(text(`已复制「${name}」`, `Copied “${name}”`)))
      .catch(() => toast.error(text('复制失败', 'Copy failed')))
  }

  const handleInsert = (name: string) => {
    const bridge = getActiveEditorBridge()
    if (!bridge) {
      toast.info(text('请先打开正文章节，再插入名字', 'Open a chapter editor first to insert'))
      return
    }
    if (!bridge.insertText(name)) {
      toast.info(text('当前章节为只读状态，无法直接插入正文', 'The current chapter is read-only and cannot be edited'))
      return
    }
    toast.success(text(`已插入正文：「${name}」`, `Inserted “${name}” into manuscript`))
  }

  const hasEditor = open && Boolean(getActiveEditorBridge())

  return (
    <InkDialog
      open={open}
      onOpenChange={setOpen}
      title={text('离线随机取名器', 'Offline Name Generator')}
      description={text('完全本地生成，点击名字可复制或直接插入当前正文光标处。', 'Generated offline. Copy or insert directly at the editor cursor.')}
      footer={(
        <>
          <Button variant="secondary" onClick={() => regenerate()}>
            <RefreshCw size={14} aria-hidden />{text('换一批', 'Regenerate')}
          </Button>
          <Button variant="primary" onClick={() => setOpen(false)}>{text('完成', 'Done')}</Button>
        </>
      )}
    >
      <div style={{ display: 'flex', flexDirection: 'column', gap: 10 }}>
        <div style={{ display: 'flex', flexWrap: 'wrap', gap: 6 }}>
          {CATEGORIES.map(cat => (
            <button
              key={cat.id}
              type="button"
              className="wa-editor-bar-btn"
              data-active={category === cat.id || undefined}
              onClick={() => {
                setCategory(cat.id)
                regenerate(cat.id, surname)
              }}
            >
              {text(cat.zh, cat.en)}
            </button>
          ))}
        </div>

        <div style={{ display: 'flex', gap: 8, alignItems: 'center' }}>
          <input
            className="wa-input"
            value={surname}
            placeholder={text('可选：固定姓氏或前缀（如：林、青云）', 'Optional fixed surname or prefix')}
            onChange={e => setSurname(e.target.value)}
            onKeyDown={e => { if (e.key === 'Enter') regenerate(category, surname) }}
          />
          <Button variant="secondary" size="sm" onClick={() => regenerate(category, surname)}>
            {text('生成', 'Generate')}
          </Button>
        </div>

        <div className="wa-name-grid">
          {names.map(name => {
            const starred = favorites.includes(name)
            return (
              <div key={name} className="wa-name-chip">
                <span>{name}</span>
                <span className="wa-name-chip-actions">
                  <button
                    type="button"
                    className="wa-mini-btn"
                    disabled={!hasEditor}
                    aria-label={text('插入正文', 'Insert into manuscript')}
                    title={hasEditor ? text('插入到正文光标处', 'Insert at editor cursor') : text('打开正文章节后可插入正文', 'Open a chapter editor to insert')}
                    onClick={() => handleInsert(name)}
                  >
                    <ArrowDownToLine size={11} />
                  </button>
                  <button
                    type="button"
                    className="wa-mini-btn"
                    aria-label={text('复制', 'Copy')}
                    title={text('复制到剪贴板', 'Copy to clipboard')}
                    onClick={() => handleCopy(name)}
                  >
                    <Copy size={11} />
                  </button>
                  <button
                    type="button"
                    className="wa-mini-btn"
                    aria-label={starred ? text('取消收藏', 'Unstar') : text('收藏', 'Star')}
                    title={starred ? text('取消收藏', 'Unstar') : text('收藏', 'Star')}
                    onClick={() => toggleFavorite(name)}
                  >
                    <Star size={11} fill={starred ? 'currentColor' : 'none'} />
                  </button>
                </span>
              </div>
            )
          })}
        </div>

        {favorites.length > 0 && (
          <div style={{ marginTop: 6 }}>
            <p className="wa-card-meta" style={{ marginBottom: 6 }}>
              {text(`已收藏备选名（${favorites.length}）`, `Saved favorites (${favorites.length})`)}
            </p>
            <div style={{ display: 'flex', flexWrap: 'wrap', gap: 6 }}>
              {favorites.map(name => (
                <button
                  key={name}
                  type="button"
                  className="wa-quick-chip wa-quick-chip--char"
                  title={hasEditor ? text('点击插入正文', 'Click to insert into manuscript') : text('点击复制到剪贴板', 'Click to copy')}
                  onClick={() => (hasEditor ? handleInsert(name) : handleCopy(name))}
                >
                  {name}
                </button>
              ))}
            </div>
          </div>
        )}
      </div>
    </InkDialog>
  )
}
