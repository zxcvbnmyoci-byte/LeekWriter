<div align="center">

[English](README_en.md) | [中文](README.md) | **日本語**

</div>

<p align="center">
  <img src="build/icon.png" width="112" height="112" alt="LeekWriter アイコン" />
</p>

<h1 align="center">LeekWriter</h1>

**長編小説向けのローカル執筆スタジオ。** 本文、大綱、細綱、下書き 1–4、登場人物、伏線、プロットツリー、メモはすべてローカルに保存され、Agent MCP で外部 AI と連携できます。

![本棚の例](docs/assets/readme/shelf-en-light.png)

## Agent の接続

設定の「Agent MCP」を有効にし、設定テキストをコピーしてご利用の Agent チャットに貼り付けてください（純粋な Rust 製 `--mcp-stdio` ブリッジを内蔵しており、Node.js は不要です）。AI 執筆中は対象の作品のみロックされ、他の作品を開くことができます。

## ローカルビルド

Rust (stable) · Node.js >= 22.15 · pnpm 11.11.0

```sh
pnpm install --frozen-lockfile
pnpm run tauri:dev
```

デスクトップビルド · `pnpm run tauri:build`

Rust チェック＆テスト · `pnpm run tauri:check && pnpm run tauri:test`

[GPL-3.0](LICENSE) · Based on work by EthanYoQ.
