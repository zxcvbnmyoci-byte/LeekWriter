<div align="center">

**English** | [中文](README.md) | [日本語](README_ja.md)

</div>

<p align="center">
  <img src="build/icon.png" width="112" height="112" alt="LeekWriter icon" />
</p>

<h1 align="center">LeekWriter</h1>

<p align="center">
  <strong>An MCP-first local writing studio built for collaborative long-form fiction with AI Agents</strong><br/>
  Pure Rust + Tauri 2 · No expensive pay-per-token API required · Open-source & ad-free
</p>

![Example library](docs/assets/readme/shelf-en-light.png)

## Why LeekWriter?

Most AI writing tools rely entirely on pay-per-token APIs—which get expensive quickly over a long novel—and bury writers under complicated model settings before they even write chapter one.

**LeekWriter** takes a different approach: its defining feature is **native MCP (Model Context Protocol)** collaboration with the **AI Agent** you already use. Keep your structured long-form workspace in LeekWriter, and let your Agent read your lore, discuss plot beats, and draft chapters directly—zero API key wrangling, dramatically lower cost, and effortless to get started.

## What is an Agent? Why use an Agent instead of buying APIs?

An **Agent** (AI agent client) is an assistant that can call local tools, read/write project materials, and collaborate with you across multi-turn discussions—such as Antigravity, Claude Code / Claude Desktop, Cursor, Codex, Gemini, Trae, WorkBuddy, Qoder, and Doubao.

For the same budget, an Agent subscription typically delivers **10x+ more usable capacity** than pay-per-token APIs, and many clients also offer generous daily or monthly free allowances—enough to write many chapters at far better value.

**What is MCP?** Think of **MCP (Model Context Protocol)** as a universal USB port for AI. Once connected, your Agent can safely read your book's setup, outline, characters, chapter blueprints, and previous chapters, and save new drafts straight back into LeekWriter without endless copy-pasting.

## Highlights

- **Native MCP + Agent collaboration**: Built-in pure Rust `--mcp-stdio` bridge (no Node.js required). Before each chapter, your Agent reads setup, outline, previous chapters, cast, and open foreshadowing—then updates changes after finalization to eliminate context drift and broken canon.
- **Structured yet flexible workflow**: Outline & Blueprint (setup, outline, characters, foreshadowing, plot tree, knowledge base) → Chapter Blueprints (final + 1–6 candidates) → Manuscript (final + 1–6 drafts + side-by-side compare). Leave any planning section blank to start writing immediately, or tell your Agent to enable **Wish Mode** to draft end-to-end.
- **Pure Rust + Tauri 2 performance**: Lightweight, fast startup, local SQLite storage, automatic 100-chapter collapsible volumes, in-editor Codex hover cards, and cross-chapter regex search & replace (including whole-book character rename).
- **Writer-first & local-first**: Eye-care themes, right-side toolbox (Notes / Format / Assist / Check / Stats), single-file TXT / Markdown import & export, Nutstore WebDAV sync, and local project backups.

## Downloads & signing disclosure

The 1.11.1 Mac image is `LeekWriter-mac-arm64-1.11.1.dmg`. Back up books before upgrading. Version 1.9.2 cannot open books upgraded to six slots. Check Releases for available builds.

- **macOS (Apple Silicon)**: When published, download `LeekWriter-mac-arm64-1.11.1.dmg` from [Releases](https://github.com/zxcvbnmyoci-byte/LeekWriter/releases/latest) (pure Rust + Tauri 2 build, ad-hoc signed, with no Developer ID signature and not notarized).
- **Windows x64**: When published, download the installer `LeekWriter_1.11.1_x64-setup.exe` or portable build `LeekWriter_1.11.1_x64-portable.exe` from [Releases](https://github.com/zxcvbnmyoci-byte/LeekWriter/releases/latest) (not code-signed; choose "Run anyway" if Windows SmartScreen prompts).

## Connect an Agent (MCP)

1. Enable MCP in **Settings → Agent MCP**, then click **Copy for Agent** to copy the MCP configuration and writing guide.
2. Open your Agent client and paste the configuration to connect automatically.
3. Manual edits to the active book are locked while AI is writing; you can still open other books. Pausing, finishing, or 10 minutes of inactivity unlocks the book automatically.

## Local build

Rust (stable) · Node.js >= 22.15 · pnpm 11.11.0

```sh
pnpm install --frozen-lockfile
pnpm run tauri:dev
```

Desktop bundle · `pnpm run tauri:build`

Rust check & tests · `pnpm run tauri:check && pnpm run tauri:test`

[GPL-3.0](LICENSE) · Based on work by EthanYoQ.
