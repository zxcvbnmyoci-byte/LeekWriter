<div align="center">

[English](README_en.md) | **中文** | [日本語](README_ja.md)

</div>

<p align="center">
  <img src="build/icon.png" width="112" height="112" alt="LeekWriter 图标" />
</p>

<h1 align="center">LeekWriter</h1>

<p align="center">
  <strong>以 MCP 为核心，与 AI Agent 协同创作的开源长篇本地写作工作台</strong><br/>
  纯 Rust + Tauri 2 驱动 · 告别昂贵 API 与繁琐配置 · 开源免费 · 永久无广告
</p>

![书房示例](docs/assets/readme/shelf-zh-light.png)

## 为什么要做 LeekWriter？

市面上的 AI 写作软件几乎全都依赖按量付费的 API——**API 价格偏贵，长篇动辄几十上百万字，成本居高不下**；而且不少软件配置繁琐、参数一堆，**上手门槛太高**，还没开始写故事就已经被折腾累了。

所以我做了 **LeekWriter**：**不让你去买昂贵的 API，也不搞复杂难懂的设置**。它最大的核心特色，就是以**原生 MCP 协议**为桥梁，让你直接用自己手边最顺手的 **AI Agent** 与软件无缝协同写作——把专业长篇工作台交给 LeekWriter，把思考与执笔交给你的 Agent，打开即用、省钱又省心。

## 什么是 Agent？为什么推荐用 Agent 而不是直接买 API？

Agent（AI 智能体客户端）是能直接调用本地工具、读写作品资料并与你多轮讨论协作的 AI 助手。常用工具包括：国内的 Trae、WorkBuddy、Qoder、豆包、豆包工作等；国外的 Antigravity、Claude Code / Claude Desktop、Cursor、Codex、Gemini 等。

为什么使用 Agent？因为同等价格下，Agent 订阅套餐的实际可用额度往往是按量付费 API 的 10 倍以上；而且不少国内 Agent（如 Trae、WorkBuddy、MiniMax Code、豆包、豆包工作等）每日签到、每月都赠送免费额度，光靠免费额度就能轻松写上很多章，性价比远高于单独买 API。

什么是 MCP？MCP（Model Context Protocol，模型上下文协议）就像是给 AI 准备的「通用 USB 接口」——连上之后，你的 Agent 就能直接安全地读取本书的大纲、人物、细纲和前文，并把写好的草稿直接存回软件，省去反复复制粘贴的麻烦。

## 核心特色

- **原生 MCP + Agent 深度协同，专治「上下文遗忘」与「吃设定」**：内置纯 Rust `--mcp-stdio` 桥接（无需安装 Node.js），一键复制配置给 Agent 即可接入。指南要求 Agent 每章动笔前核对设定、大纲、人物关系、伏笔、剧情树、本地资料和前文，定稿后按授权更新记录。
- **主流程清晰、零门槛上手**：`蓝图大纲`（作品设定、大纲构架、人物关系、伏笔安排、剧情树、本地资料库）→ `章节细纲`（定稿 + 1–6 候选方案）→ `章节正文`（定稿 + 草稿 1–6 + 全宽双栏「对比精选」）。全部前置项均可留空直接开写，也可对 Agent 说一句 **「开启许愿模式」** 自动完成草稿。
- **纯 Rust 驱动，轻盈飞快**：基于 **Tauri 2 + 纯 Rust 后端 + 本地 SQLite**，极低内存占用、秒开即写；支持每 100 章自动分卷折叠与按卷统计字数、设定词条自动悬浮卡片、全书正则查找替换（角色一键改名）。
- **作家助手与本地主权**：多套护眼纸墨主题、右侧工具栏（灵感 / 排版 / 辅助 / 检测 / 统计）、支持单次导入 TXT / Markdown 原稿并随时无损导出；全部数据保存在本机作品目录，支持**坚果云 WebDAV 同步**与一键项目备份，内置简体中文 / 繁體中文 / English / 日本語。

## 推荐创作工作流：步步共创，彻底告别「吃设定」

- **先立骨架，再磨血肉**：建议先让 AI Agent 起草作品设定与大纲构架，再推进到章节细纲，最后落笔正文、满意后定稿；每一步都可以和 Agent 充分讨论、修改，再逐章打磨。
- **连载动态同步，越写越稳**：连载期间让 Agent 实时更新人物关系和伏笔安排，剧情树与本地资料库按需启用。这样 Agent 每章动笔前都会先通过 MCP 查阅设定、前文与伏笔，定稿后再回写最新变化，从根本上缓解 AI 写作「上下文遗忘」和「吃设定」的痛点。
- **想直接开写？一句话「开启许愿模式」**：如果你不想提前填任何前置设定，也可以把设定、大纲、细纲全部留空，直接对 Agent 说一句 **「开启许愿模式」**，告诉它写到哪一章，由它用 MCP 从零建书、逐章写入正文。大纲、细纲和正文各有六份草稿，在「辅助」中可一键选稿定稿。只有明确授权后，Agent 才能代为定稿。

## 三步连接你的 Agent (MCP)

1. 在「设置 → Agent MCP」中开启 MCP，点击「复制给 Agent」复制连接配置。
2. 打开你常用的 Agent（如 Trae、WorkBuddy、Qoder、豆包、Antigravity、Claude Code、Cursor、Codex、Gemini 等），粘贴发送配置文本即可自动接通。
3. 可同时写多本书。每本书的封面会显示写作状态，点「停止并解锁」即可接手该书。许愿模式默认空闲 60 分钟后释放，协作模式为 10 分钟。

## 下载与签名说明

本次 1.12.2 的 Mac 安装镜像为 `LeekWriter-mac-arm64-1.12.2.dmg`。请备份作品后升级。新格式支持六份草稿，1.9.2 无法打开升级后的作品。在线下载以实际发布的版本为准。

- **macOS (Apple Silicon)**：发布后可前往 [Releases](https://github.com/zxcvbnmyoci-byte/LeekWriter/releases/latest) 下载 `LeekWriter-mac-arm64-1.12.2.dmg`（纯 Rust + Tauri 2 构建，仅使用 ad-hoc 签名，未使用 Developer ID 签名或公证；首次打开如遇系统拦截，请在「系统设置 → 隐私与安全性」中选择「仍要打开」）。
- **Windows x64**：发布后可前往 [Releases](https://github.com/zxcvbnmyoci-byte/LeekWriter/releases/latest) 下载安装版 `LeekWriter_1.12.2_x64-setup.exe` 或便携免安装版 `LeekWriter_1.12.2_x64-portable.exe`（安装包未进行代码签名，首次运行如遇 SmartScreen 提示请选择「仍要运行」）。

[深色书房预览](docs/assets/readme/shelf-zh-dark.png)

## 本地构建

Rust (stable) · Node.js >= 22.15 · pnpm 11.11.0

```sh
pnpm install --frozen-lockfile
pnpm run tauri:dev
```

桌面打包 · `pnpm run tauri:build`

Rust 检查与测试 · `pnpm run tauri:check && pnpm run tauri:test`

## 致谢与说明

本项目最初参考并受启发于开源项目 [书童（AI-Novel-Writer）](https://github.com/EthanYoQ/AI-Novel-Writer)，在此向原作者 [@EthanYoQ](https://github.com/EthanYoQ) 致谢。

在此基础上，**LeekWriter** 已按照作者自己的创作理念进行了彻底重构：后端全面采用 **Rust（Tauri 2）** 重写，AI 协作方式也从传统的**内置 API 调用**转向**原生 MCP + 外部 AI Agent 协同写作**，整体创作流程与交互架构均已重新设计，**99% 以上的代码均已重写**，成为一款独立演进的长篇小说本地写作工作台。

[GPL-3.0](LICENSE)
