import { LockKeyhole } from 'lucide-react'
import { pluralEn } from '../../../shared/plural-en'
import CopyAgentGuide from '../CopyAgentGuide'
import { useEffect, useState } from 'react'
import { useLocaleStore } from '../../../stores/locale-store'
import type { WritingActivity, LeekWriterMcpState } from '../../../shared/ipc-channels'
import { ipc } from '../../../services/ipc-client'
import { Check } from '../../ui/Check'

const ERROR_COPY: Record<NonNullable<LeekWriterMcpState['error']>, readonly [string, string]> = {
  'port-in-use': ['MCP 端口已被占用。请释放端口后重新启用。', 'The MCP port is in use. Free the port and enable MCP again.'],
  'start-failed': ['MCP 启动失败。请检查本机端口和凭据文件。', 'MCP could not start. Check the local port and credential file.'],
  'save-failed': ['MCP 设置保存失败。请检查应用数据目录是否可写。', 'The MCP setting could not be saved. Check whether the app data folder is writable.'],
}

const ACTIONS: Record<string, readonly [string, string]> = {
  discussion: ['讨论模式', 'Discussion'], collaboration: ['协作模式', 'Collaboration'], wish: ['许愿模式', 'Wish mode'],
  open_book: ['接手续写', 'Resume book'],
  set_mode: ['切换模式', 'Switch mode'],
  started: ['开始写作', 'Writing started'], paused: ['已暂停', 'Paused'], finished: ['已完成', 'Finished'],
  timeout: ['超时解锁', 'Idle timeout'], disabled: ['服务关闭', 'Service stopped'],
  finalize: ['定稿', 'Finalize'], save_creative_variant: ['保存候选', 'Save candidate'],
  save_draft: ['保存正文', 'Save draft'], add_chapter: ['新增章节', 'Add chapter'],
  edit_draft_version: ['编辑稿件', 'Edit version'], save_outline: ['保存大纲', 'Save outline'],
  add_note: ['添加随记', 'Add note'], save_blueprint: ['保存细纲', 'Save chapter plan'],
  update_setup: ['修改设定', 'Update setup'], save_architecture: ['保存架构', 'Save architecture'],
  save_character: ['更新角色', 'Update character'], save_plot_tree: ['保存剧情树', 'Save plot tree'],
  save_thread: ['保存线索', 'Save thread'], assign_thread: ['分配线索', 'Assign thread'],
  confirm_thread_event: ['确认线索', 'Confirm thread'], save_review: ['保存审稿', 'Save review'],
  save_revision: ['保存修订', 'Save revision'], accept_revision: ['采纳修订', 'Accept revision'],
  apply_annotations: ['应用批注', 'Apply annotations'], reopen_chapter: ['重开章节', 'Reopen chapter'],
  restore_chapter: ['恢复章节', 'Restore chapter'], import_knowledge: ['导入资料', 'Import knowledge'],
  save_knowledge: ['保存资料', 'Save knowledge'], reindex_knowledge: ['重建索引', 'Reindex knowledge'],
  add_reference: ['添加参考资料', 'Add reference'], set_image: ['更换图片', 'Set image'],
  create_book: ['新建作品', 'Create book'], read_project: ['读取作品', 'Read book'], read_chapter: ['读取章节', 'Read chapter'],
  read_writing_context: ['读取写作上下文', 'Read writing context'],
  read_creative_variants: ['读取候选版本', 'Read candidates'],
  read_characters: ['读取人物档案', 'Read characters'],
  read_chapter_codex: ['核对本章人物', 'Check chapter cast'],
  read_plot: ['读取剧情与伏笔', 'Read plot & threads'],
  open_view: ['切换页面', 'Open view'],
  exempt_blueprint_finding: ['忽略细纲提示', 'Dismiss plan finding'],
}

function ActivityLog() {
  const text = useLocaleStore(s => s.text)
  const [entries, setEntries] = useState<WritingActivity[]>([])
  const [failed, setFailed] = useState(false)
  useEffect(() => {
    let version = 0
    const refresh = () => {
      const request = ++version
      void ipc.invoke('leekwriter-mcp:activity').then(items => {
        if (version !== request) return
        setEntries(Array.isArray(items) ? items : [])
        setFailed(false)
      }).catch(() => { if (version === request) setFailed(true) })
    }
    const off = ipc.on('project:leekwriter-mcp-change', change => {
      if (change.resource === 'activity') refresh()
    })
    refresh()
    return () => { version++; off() }
  }, [])
  return <section className="stage-set-row">
    <div>
      <h3 className="stage-set-row-title">{text('Agent 活动记录', 'Agent activity')}</h3>
      <p className="stage-set-row-desc">{text('仅显示本次启动后最近 50 条操作，不记录正文。正负数表示写入正文时的净增字数。', 'Last 50 events since launch. No prose is logged. Signed counts show net changes for prose edits.')}</p>
      {failed ? <p role="alert">{text('无法读取活动记录', 'Activity unavailable')}</p>
        : !entries.length ? <p className="stage-set-row-desc">{text('还没有写作记录', 'No writing activity yet')}</p>
          : <ol className="mcp-activity">{entries.map(({ at, book, action, chapter, delta, failed }, index) => {
            const label = ACTIONS[action.replace(/^leekwriter_/, '')]
            return <li key={at + '-' + index}>
              <time>{new Date(at).toLocaleTimeString()}</time>
              <span>{book}{chapter !== undefined && text(` · 第 ${chapter} 章`, ` · Ch. ${chapter}`)}</span>
              <strong>{label ? text(...label) : action}{failed && text('失败', ' failed')}
                {delta !== undefined && text(` · ${delta > 0 ? '+' : ''}${delta} 字`, ` · ${delta > 0 ? '+' : ''}${delta} ${pluralEn(Math.abs(delta), 'word')}`)}</strong>
            </li>
          })}</ol>}
    </div>
  </section>
}

export default function LeekWriterMcpSection() {
  const text = useLocaleStore(s => s.text)
  const [state, setState] = useState<LeekWriterMcpState>()
  const [saving, setSaving] = useState(false)
  const [unavailable, setUnavailable] = useState(false)

  useEffect(() => {
    let active = true
    void ipc.invoke('leekwriter-mcp:get-state').then(
      result => { if (active) setState(result) },
      () => { if (active) setUnavailable(true) },
    )
    return () => { active = false }
  }, [])

  const toggle = async (enabled: boolean) => {
    setSaving(true)
    setUnavailable(false)
    try {
      setState(await ipc.invoke('leekwriter-mcp:set-enabled', enabled))
    } catch {
      setUnavailable(true)
    } finally {
      setSaving(false)
    }
  }

  const label = text('启用 MCP', 'Enable MCP')
  const status = saving ? text('正在切换…', 'Applying…')
    : !state ? unavailable ? text('状态不可用', 'Status unavailable') : text('正在读取状态…', 'Loading status…')
      : state.running ? text('已启用', 'Enabled')
        : state.enabled ? text('服务未运行', 'Service stopped') : text('已关闭', 'Disabled')
  const error = unavailable ? text('无法连接 LeekWriter 的 MCP 设置。请重新打开此页后重试。', 'Could not reach the MCP settings. Reopen this page and try again.')
    : state?.error ? text(...ERROR_COPY[state.error]) : null

  return (
    <div className="stage-set-rows">
      <div className="wa-mcp-intro" role="note" aria-label={text('什么是 Agent 与 MCP', 'What are Agents and MCP')}>
        <p className="wa-mcp-intro-title">{text('什么是 Agent？为什么推荐用 Agent 而不是直接买 API？', 'What is an Agent, and why use it instead of raw APIs?')}</p>
        <p className="wa-mcp-intro-text">
          {text(
            'Agent（AI 智能体客户端）是能直接调用本地工具、读写作品资料并与你多轮讨论协作的 AI 助手。常用工具包括：国内的 Trae、WorkBuddy、Qoder、豆包、豆包工作等；国外的 Antigravity、Claude Code / Claude Desktop、Cursor、Codex、Gemini 等。',
            'An Agent is an AI client that connects to local tools via MCP to read, discuss, and edit your book directly. Popular options include Antigravity, Claude Code / Claude Desktop, Cursor, Codex, Gemini, as well as Trae, WorkBuddy, Qoder, and Doubao.',
          )}
        </p>
        <p className="wa-mcp-intro-text">
          {text(
            '为什么使用 Agent？因为同等价格下，Agent 订阅套餐的实际可用额度往往是按量付费 API 的 10 倍以上；而且不少国内 Agent（如 Trae、WorkBuddy、MiniMax Code、豆包、豆包工作等）每日签到、每月都赠送免费额度，光靠免费额度就能轻松写上很多章，性价比远高于单独买 API。',
            'Why use an Agent? For the same budget, Agent subscriptions typically offer 10× or more usage than pay-per-token APIs. Many platforms (such as Trae, WorkBuddy, MiniMax Code, and Doubao) also include daily check-in bonuses and monthly free quotas—enough to draft dozens of chapters for free.',
          )}
        </p>
        <p className="wa-mcp-intro-text">
          {text(
            '什么是 MCP？MCP（Model Context Protocol，模型上下文协议）就像是给 AI 准备的「通用 USB 接口」——连上之后，你的 Agent 就能直接安全地读取本书的大纲、人物、细纲和前文，并把写好的草稿直接存回软件，省去反复复制粘贴的麻烦。',
            'What is MCP? Model Context Protocol acts like a universal USB port for AI—once connected, your Agent can safely read your outline, characters, blueprints, and prior chapters and save drafts right back into LeekWriter without manual copy-pasting.',
          )}
        </p>
      </div>
      <div className="stage-set-row">
        <div>
          <div className="stage-mcp-heading">
            <p className="stage-set-row-title stage-set-feature">{label}</p>
            <p className="stage-set-row-desc">{text('先启用 MCP，然后再打开你的 Agent。', 'Enable MCP first, then open your Agent.')}</p>
          </div>
          <p className="stage-set-row-desc" role="status">{status}</p>
        </div>
        <div className="stage-set-row-ctl">
          <Check kind="switch" checked={state?.enabled ?? false} disabled={!state || saving}
            onChange={enabled => void toggle(enabled)} label={<span className="stage-visually-hidden">{label}</span>} />
        </div>
        {error && <p className="stage-set-row-extra stage-set-error" role="alert">{error}</p>}
      </div>
      <div className="stage-set-row stage-mcp-connect">
        <div className="stage-mcp-connect-head">
          <p className="stage-set-row-title">{text('连接本写作软件', 'Connect this writing studio')}</p>
          <CopyAgentGuide />
        </div>
        <p className="stage-mcp-instructions">
          <span>{text(
            '点击「复制给 Agent」，把复制的文本（连接配置和写作指南）发给你的 Agent。',
            'Click “Copy for Agent” and send the copied text (connection settings and writing guide) to your Agent.',
          )}</span>
          <span>{text(
            '可在对话中选择讨论、协作或许愿模式来创作你的作品。',
            'Choose discussion, collaboration or Wish mode in the chat to work on your book.',
          )}</span>
        </p>
        <p className="stage-mcp-lock">
          <LockKeyhole size={14} aria-hidden />
          <span>{text(
            '书架上的「AI 正在写作」提醒你暂时别改这本书。点「停止并解锁」，AI 就不能继续写入这本书。其他作品不受影响。',
            '“AI writing” on the cover reminds you to hold off editing. “Stop & unlock” ends AI writes to that book. Other books are unaffected.',
          )}</span>
        </p>
      </div>
      <ActivityLog />
    </div>
  )
}
