<div align="center">

**English** | [中文](README.md) | [日本語](README_ja.md)

</div>

<p align="center">
  <img src="build/icon.png" width="112" height="112" alt="LeekWriter icon" />
</p>

<h1 align="center">LeekWriter</h1>

**A local-first writing studio for long-form fiction.** Drafts, 4-slot outlines/blueprints/drafts, characters, foreshadowing, plot trees and notes stay on your computer. Open-source, ad-free, and built for local Agent MCP collaboration.

![Example library](docs/assets/readme/shelf-en-light.png)

## Highlights

- **Structured workflow**: Outline & Blueprint (setup, outline structure, characters, foreshadowing, plot tree, knowledge base) → Chapter Blueprints (final + slots 1–4) → Manuscript (final + drafts 1–4 + full-width side-by-side compare).
- **Long-form tooling**: Automatic 100-chapter collapsible volumes with per-volume word counts, in-editor Codex hover cards, and cross-chapter global search & regex batch replace (including whole-book character rename).
- **Writer-friendly tools**: Eye-care themes, right-side toolbox (Notes / Format / Assist / Check / Stats), Nutstore WebDAV sync, local archives, and single-file TXT / Markdown import before the first draft.

## Downloads & signing disclosure

- **Windows x64**: Tauri 2 installer (not code-signed; choose "Run anyway" if Windows SmartScreen prompts).
- **macOS (Apple Silicon)**: `LeekWriter-mac-arm64-1.7.1-tauri.dmg` (pure Rust + Tauri 2 build, ad-hoc signed, with no Developer ID signature and not notarized).

## Connect an Agent (MCP)

1. Enable MCP in **Settings → Agent MCP**, then click **Copy for Agent** to copy the MCP configuration and writing guide.
2. Open your Agent client (Antigravity, Claude Code / Desktop, Cursor, Codex, Gemini, Trae, WorkBuddy, Qoder, etc.) and paste the configuration (powered by native Rust `--mcp-stdio`, no Node.js required).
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
