import { existsSync, readFileSync } from 'node:fs'
import { describe, expect, it } from 'vitest'

describe('fast test tier', () => {
  it('only skips test files that still exist', () => {
    const slow: string[] = JSON.parse(readFileSync('test/slow-tests.json', 'utf8'))
    expect(slow.filter(file => !existsSync(file))).toEqual([])
    expect(new Set(slow).size).toBe(slow.length)
  })
})
