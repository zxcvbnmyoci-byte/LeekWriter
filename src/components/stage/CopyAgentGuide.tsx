import { useEffect, useState } from 'react'
import { createPortal } from 'react-dom'
import { CircleCheck, CircleAlert, Copy } from 'lucide-react'
import { ipc } from '../../services/ipc-client'
import { useLocaleStore } from '../../stores/locale-store'
import { Button } from '../ui/Button'
import { useInkOverlayHost } from '../ui/ink-overlay'
import zhGuide from './agent-guide.zh-CN.md?raw'
import enGuide from './agent-guide.en-US.md?raw'

function guide(config: string, text: (zh: string, en: string) => string) {
  const { yauwriter } = JSON.parse(config).mcpServers
  const endpoint = 'http://127.0.0.1:' + (yauwriter.env?.YAUWRITER_MCP_PORT ?? 43129) + '/mcp'
  // Localize the instructions only. Converting characters in a native path can break the executable.
  return [
    text(zhGuide, enGuide).trimEnd(),
    text('以下为 stdio 配置。程序自动处理认证并转发到', 'The stdio bridge handles authentication and forwards requests to') + ' ' + endpoint,
    '```json\n' + config + '\n```',
  ].join('\n\n')
}

export default function CopyAgentGuide({ compact = false }: { compact?: boolean }) {
  const text = useLocaleStore(s => s.text)
  const label = text('复制给 Agent', 'Copy for Agent')
  const host = useInkOverlayHost()
  const [notice, setNotice] = useState<{ copied: boolean } | null>(null)
  useEffect(() => {
    if (!notice) return
    const timer = window.setTimeout(() => setNotice(null), 2000)
    return () => window.clearTimeout(timer)
  }, [notice])

  async function copy() {
    try {
      const config = await ipc.invoke('yauwriter-mcp:config')
      await navigator.clipboard.writeText(guide(config, text))
      setNotice({ copied: true })
    } catch {
      setNotice({ copied: false })
    }
  }

  return (
    <>
      <Button variant={compact ? 'icon' : 'text'} size="sm" aria-label={label}
        title={text('复制本机 MCP 配置、逐章写作与设定核对指南', 'Copy local MCP configuration and writing instructions')}
        onClick={() => void copy()}>
        <Copy size={15} aria-hidden="true" />{!compact && label}
      </Button>
      {notice && host && createPortal(
        <div className="stage-copy-notice" role={notice.copied ? 'status' : 'alert'} aria-atomic="true">
          {notice.copied ? <CircleCheck size={23} aria-hidden /> : <CircleAlert size={23} aria-hidden />}
          <div>
            <strong>{notice.copied
              ? text('连接配置和写作指南已复制', 'Configuration and writing guide copied')
              : text('复制失败', 'Copy failed')}</strong>
            <p>{notice.copied
              ? text('请粘贴到 Agent 的对话框中并发送。', 'Paste the text into your Agent chat and send it.')
              : text('请再点一次「复制给 Agent」。', 'Please click “Copy for Agent” again.')}</p>
          </div>
        </div>,
        host,
      )}
    </>
  )
}
