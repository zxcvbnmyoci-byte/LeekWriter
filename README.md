<div align="center">

[English](README_en.md) | **中文** | [日本語](README_ja.md)

</div>

<p align="center">
  <img src="build/icon.png" width="112" height="112" alt="LeekWriter 图标" />
</p>

<h1 align="center">LeekWriter</h1>

**面向长篇小说的本地写作工作台。** 正文、大纲、章节细纲、草稿 1–4、人物关系、伏笔、剧情树与灵感随记全部保存在本机作品目录，开源免费、永久无广告，支持通过本地 Agent MCP 与外部 AI 协作。

![书房示例](docs/assets/readme/shelf-zh-light.png)

## 核心特性

- **主流程工作台**：`蓝图大纲`（作品设定、大纲构架、人物关系、伏笔、剧情树、本地资料库）→ `章节细纲`（细纲定稿 + 1–4 候选）→ `章节正文`（正文定稿 + 草稿 1–4 + 全宽双栏「对比精选」）。
- **长篇结构与设定防吃设定**：每 100 章自动分卷折叠与按卷统计字数、正文/细纲内设定词条自动悬浮卡片（Codex 联动）、跨章节全局查找与正则批量替换（支持全书角色一键改名）。
- **作家助手体验**：护眼多主题、右侧工具栏（灵感 / 排版 / 辅助 / 检测 / 统计）、坚果云 WebDAV 同步与本地项目备份、简体中文 / 繁體中文 / English / 日本語。
- **从半部书开始**：支持在开始写作正文前单次导入单个 TXT 或 Markdown 原稿，并随时导出 TXT 或 Markdown。

## 下载与签名说明

- **Windows x64**：Tauri 2 安装包（安装包未进行代码签名，首次运行如遇 SmartScreen 提示请选择「仍要运行」）。
- **macOS (Apple Silicon)**：`LeekWriter-mac-arm64-1.7.1-tauri.dmg`（纯 Rust + Tauri 2 构建，仅使用 ad-hoc 签名，未使用 Developer ID 签名或公证；未使用 Developer ID 签名时，首次打开请在系统设置 → 隐私与安全性中允许打开）。

## 连接 Agent (MCP)

1. 在「设置 → Agent MCP」中先启用 MCP，点击「复制给 Agent」复制本软件的 MCP 配置文本。
2. 打开你常用的 Agent（如 Trae、WorkBuddy、Qoder、豆包、Antigravity、Claude Code、Cursor、Codex、Gemini 等），粘贴发送配置文本即可连接（内置纯 Rust `--mcp-stdio` 桥接，无需本机安装 Node.js）。
3. 当前作品 AI 写作期间无法人工操作，但你可以打开其他作品；暂停、完成或连续 10 分钟未收到操作时，该作品自动解锁。

[深色书房](docs/assets/readme/shelf-zh-dark.png)

## 本地构建

Rust (stable) · Node.js >= 22.15 · pnpm 11.11.0

```sh
pnpm install --frozen-lockfile
pnpm run tauri:dev
```

桌面打包 · `pnpm run tauri:build`

Rust 检查与测试 · `pnpm run tauri:check && pnpm run tauri:test`

[GPL-3.0](LICENSE) · Based on work by EthanYoQ.
