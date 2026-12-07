import { describe, expect, test } from 'vitest'
import { needsInitialFetch } from './initial-fetch.js'

describe('needsInitialFetch', () => {
  test('returns true for an active thread with zero stored posts', () => {
    expect(needsInitialFetch({ res: [], status: 'active' })).toBe(true)
  })

  test('returns true for a warned thread with zero stored posts', () => {
    expect(needsInitialFetch({ res: [], status: 'warned' })).toBe(true)
  })

  test('returns false for a dead thread with zero stored posts', () => {
    expect(needsInitialFetch({ res: [], status: 'dead' })).toBe(false)
  })

  test('returns false when at least one stored post already exists', () => {
    expect(needsInitialFetch({ res: [{ num: 1 }], status: 'active' })).toBe(false)
    expect(needsInitialFetch({ res: [{ num: 1 }], status: 'dead' })).toBe(false)
  })

  test('returns false for missing or malformed responses', () => {
    expect(needsInitialFetch(null)).toBe(false)
    expect(needsInitialFetch(undefined)).toBe(false)
    expect(needsInitialFetch({})).toBe(false)
  })
})
