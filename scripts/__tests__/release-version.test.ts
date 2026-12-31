import { readFileSync } from 'node:fs'
import { describe, expect, it } from 'vitest'

describe('release metadata', () => {
  it('has a valid package version and matching Tauri & Cargo versions', () => {
    const pkg = JSON.parse(readFileSync('package.json', 'utf8')) as { version: string }
    const tauriConf = JSON.parse(readFileSync('src-tauri/tauri.conf.json', 'utf8')) as { version: string }
    const cargoToml = readFileSync('src-tauri/Cargo.toml', 'utf8')
    expect(pkg.version).toMatch(/^\d+\.\d+\.\d+(?:-[0-9A-Za-z]+(?:[.-][0-9A-Za-z]+)*)?$/u)
    expect(tauriConf.version).toBe(pkg.version)
    expect(cargoToml).toContain(`version = "${pkg.version}"`)
    const notes = readFileSync(`.release/notes/v${pkg.version}.md`, 'utf8')
    expect(notes.split(/\r?\n/u)[0].trim()).toBe(`# ${pkg.version}`)
  })

  it('documents current desktop downloads and signing disclosures in both READMEs', () => {
    const pkg = JSON.parse(readFileSync('package.json', 'utf8')) as { version: string }
    const chineseReadme = readFileSync('README.md', 'utf8')
    const englishReadme = readFileSync('README_en.md', 'utf8')

    for (const readme of [chineseReadme, englishReadme]) {
      for (const expected of ['Windows x64', 'Apple Silicon', `LeekWriter-mac-arm64-${pkg.version}.dmg`]) {
        expect(readme).toContain(expected)
      }
    }

    for (const expected of [
      '未进行代码签名',
      'ad-hoc 签名',
      '未使用 Developer ID 签名',
      '未使用 Developer ID 签名或公证',
    ]) expect(chineseReadme).toContain(expected)

    for (const expected of [
      'not code-signed',
      'ad-hoc signed',
      'no Developer ID signature',
      'not notarized',
    ]) expect(englishReadme).toContain(expected)
  })

  it('keeps stale Mythpen and Electron branding out of package metadata', () => {
    const releaseConfig = readFileSync('package.json', 'utf8')
    expect(releaseConfig.toLowerCase()).not.toContain('mythpen')
    expect(releaseConfig).not.toContain('"electron"')
    expect(releaseConfig).not.toContain('better-sqlite3')
  })
})
