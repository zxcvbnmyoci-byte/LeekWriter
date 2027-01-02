import { Feather, Unlock } from 'lucide-react'
import type { WritingLock } from '../../shared/ipc-channels'
import { stopWriting } from '../../services/agent-writing'
import { useLocaleStore } from '../../stores/locale-store'

export function AgentRibbon({ lock }: { lock: WritingLock }) {
  const text = useLocaleStore(s => s.text)
  return <div className="agent-ribbon">
    <strong role="status"><Feather size={15} aria-hidden />{lock.preparing
      ? text('正在交接', 'Handing off')
      : text('AI 正在写作', 'AI writing')}</strong>
    <button type="button" onClick={() => void stopWriting(lock)}
      aria-label={text(`停止 AI 写作并解锁《${lock.name}》`, `Stop AI and unlock “${lock.name}”`)}
      title={text('解锁后，AI 将停止写入这本书', 'Unlocking stops AI writes to this book')}>
      <Unlock size={13} aria-hidden />{text('停止并解锁', 'Stop & unlock')}
    </button>
  </div>
}
