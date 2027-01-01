import { Feather, Pause } from 'lucide-react'
import { useWriting } from '../../services/agent-writing'
import { ipc } from '../../services/ipc-client'
import { useLocaleStore } from '../../stores/locale-store'
import { toast } from '../ui/Toast'

export function AgentRibbon() {
  const lock = useWriting(s => s.lock)
  const text = useLocaleStore(s => s.text)
  if (!lock) return null
  return <section className="agent-ribbon" aria-label={text('Agent 写作状态', 'Agent writing status')}>
    <Feather size={18} aria-hidden />
    <strong role="status">{lock.preparing
      ? text('正在交接作品…', 'Handing off…')
      : text(`Agent 正在写《${lock.name}》`, `Agent is writing “${lock.name}”`)}</strong>
    <span>{lock.finalizationAccess === 'replace'
      ? text('许愿模式 · 可定稿和替换已有定稿', 'Wish mode · Can finalize and replace finals')
      : lock.finalizationAccess === 'draftsOnly'
        ? text('许愿模式 · 只存草稿', 'Wish mode · Drafts only')
      : lock.finalizationAccess === 'new'
        ? text('许愿模式 · 仅可新增定稿', 'Wish mode · New finals only')
        : text('协作模式 · 其他作品可正常编辑', 'Collaboration · Other books remain available')}</span>
    <button type="button" onClick={() => void ipc.invoke('leekwriter-mcp:pause', lock.id)
      .catch(() => toast.error(text('暂停失败，请重试', 'Could not pause. Try again.')))}>
      <Pause size={14} aria-hidden />{text('暂停并解锁', 'Pause & unlock')}
    </button>
  </section>
}
