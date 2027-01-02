<div align="center">

[English](README_en.md) | [中文](README.md) | **日本語**

</div>

<p align="center">
  <img src="build/icon.png" width="112" height="112" alt="LeekWriter アイコン" />
</p>

<h1 align="center">LeekWriter</h1>

**ネイティブ MCP を核に、外部 AI Agent と協働する長編小説向けローカル執筆スタジオ。** 高額な従量課金 API や煩雑な設定は不要。純粋な Rust + Tauri 2 駆動で、本文・大綱・細綱・下書き 1–6・登場人物・伏線・プロットツリーをすべてローカルに保存し、お使いの AI Agent とシームレスに長編を執筆できます。

![本棚の例](docs/assets/readme/shelf-en-light.png)

## 特徴

- **MCP × AI Agent 協働執筆**：純粋な Rust 製 `--mcp-stdio` ブリッジを内蔵（Node.js 不要）。Antigravity、Claude Code / Desktop、Cursor、Codex、Gemini、Trae などの Agent から設定・大綱・前文・伏線を直接参照して執筆でき、設定崩壊や文脈忘れを防ぎます。
- **高コスパで始めやすい**：API 従量課金より圧倒的にコスパの良い Agent のサブスクリプション枠・無料枠をそのまま活用可能。
- **長編向けワークスペース**：100 章ごとの自動巻折りたたみ、1–6 候補の比較・定稿、全章一括置換、ローカル SQLite 保存、Nutstore WebDAV 同期に対応。

## ダウンロード

1.12.2 の Mac 用イメージは `LeekWriter-mac-arm64-1.12.2.dmg` です。更新前に作品をバックアップしてください。1.9.2 では新形式の作品を開けません。

- **macOS (Apple Silicon)**：[Releases](https://github.com/zxcvbnmyoci-byte/LeekWriter/releases/latest) で公開後、`LeekWriter-mac-arm64-1.12.2.dmg` をダウンロードできます（ad-hoc 署名版）。
- **Windows x64**：[Releases](https://github.com/zxcvbnmyoci-byte/LeekWriter/releases/latest) で公開後、インストーラー版 `LeekWriter_1.12.2_x64-setup.exe` またはポータブル版 `LeekWriter_1.12.2_x64-portable.exe` をダウンロードできます。

## Agent の接続

設定の「Agent MCP」を有効にし、設定テキストをコピーしてご利用の Agent チャットに貼り付けてください。複数の作品を同時に執筆できます。表紙のボタンで作品ごとに AI の執筆を停止できます。

## ローカルビルド

Rust (stable) · Node.js >= 22.15 · pnpm 11.11.0

```sh
pnpm install --frozen-lockfile
pnpm run tauri:dev
```

デスクトップビルド · `pnpm run tauri:build`

Rust チェック＆テスト · `pnpm run tauri:check && pnpm run tauri:test`

[GPL-3.0](LICENSE) · Based on work by EthanYoQ.
