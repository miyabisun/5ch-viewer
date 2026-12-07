import { describe, expect, test } from 'vitest'
import {
  NEXT_THREAD_SIMILARITY_THRESHOLD,
  isNextThreadCandidate,
  isSameThread,
  normalizeTitleForSimilarity,
  parseFivechThreadUrl,
  titleSimilarity,
} from './thread-url.js'

describe('parseFivechThreadUrl', () => {
  test('parses 5ch.io and 5ch.net read.cgi URLs', () => {
    expect(parseFivechThreadUrl('https://egg.5ch.io/test/read.cgi/applism/1771127145/')).toEqual({
      server: 'egg',
      board: 'applism',
      thread_id: '1771127145',
      href: 'https://egg.5ch.io/test/read.cgi/applism/1771127145/',
      canonicalUrl: 'https://egg.5ch.io/test/read.cgi/applism/1771127145/',
    })

    expect(
      parseFivechThreadUrl('http://kizuna.5ch.net/test/read.cgi/iPhone/1773047861/l50'),
    ).toEqual({
      server: 'kizuna',
      board: 'iPhone',
      thread_id: '1773047861',
      href: 'http://kizuna.5ch.net/test/read.cgi/iPhone/1773047861/l50',
      canonicalUrl: 'https://kizuna.5ch.io/test/read.cgi/iPhone/1773047861/',
    })
  })

  test('parses short form URLs and normalizes ttp/ttps schemes', () => {
    expect(parseFivechThreadUrl('https://kizuna.5ch.io/iPhone/1771127145/')).toEqual({
      server: 'kizuna',
      board: 'iPhone',
      thread_id: '1771127145',
      href: 'https://kizuna.5ch.io/iPhone/1771127145/',
      canonicalUrl: 'https://kizuna.5ch.io/test/read.cgi/iPhone/1771127145/',
    })

    expect(parseFivechThreadUrl('ttps://egg.5ch.io/test/read.cgi/applism/1771127146')).toEqual({
      server: 'egg',
      board: 'applism',
      thread_id: '1771127146',
      href: 'https://egg.5ch.io/test/read.cgi/applism/1771127146',
      canonicalUrl: 'https://egg.5ch.io/test/read.cgi/applism/1771127146/',
    })

    expect(parseFivechThreadUrl('ttp://egg.5ch.net/applism/1771127147/')).toEqual({
      server: 'egg',
      board: 'applism',
      thread_id: '1771127147',
      href: 'http://egg.5ch.net/applism/1771127147/',
      canonicalUrl: 'https://egg.5ch.io/test/read.cgi/applism/1771127147/',
    })
  })

  test('rejects non-5ch, non-thread, malformed, and unsafe URLs', () => {
    const rejected = [
      '',
      null,
      undefined,
      'https://example.com/test/read.cgi/applism/1771127145/',
      'https://eagle.2ch.net/test/read.cgi/news/1700000000/',
      'https://evil5ch.io/test/read.cgi/applism/1771127145/',
      'https://a.b.5ch.io/test/read.cgi/applism/1771127145/',
      'https://egg.5ch.io:8080/test/read.cgi/applism/1771127145/',
      'https://user@egg.5ch.io/test/read.cgi/applism/1771127145/',
      'https://egg.5ch.io/applism/',
      'https://egg.5ch.io/applism/subback.html',
      'https://egg.5ch.io/applism/dat/1771127145.dat',
      'https://egg.5ch.io/applism/1771127145.jpg',
      'https://egg.5ch.io/test/read.cgi/applism/notanumber/',
      'javascript:alert(1)',
    ]
    for (const url of rejected) {
      expect(parseFivechThreadUrl(url), String(url)).toBeNull()
    }
  })
})

describe('titleSimilarity & isNextThreadCandidate', () => {
  test('normalizes NFKC, whitespace, case, and sequential numbers', () => {
    expect(normalizeTitleForSimilarity('なんJBLAC(ブルアカ)部★503 【転載禁止】')).toBe(
      normalizeTitleForSimilarity('なんＪＢＬＡＣ（ブルアカ）部★504【転載禁止】'),
    )
    expect(normalizeTitleForSimilarity('   12345 678  ')).toBe('')
    expect(normalizeTitleForSimilarity('')).toBe('')
  })

  test('scores matching next threads high across spacing, width, and digit length changes', () => {
    const similarPairs = [
      [
        '【ブルアカ】ブルーアーカイブ -Blue Archive- Part5843',
        '【ブルアカ】ブルーアーカイブ -Blue Archive- Part5844',
      ],
      ['テストスレ Part09', 'テストスレ Part10'],
      ['なんJBLAC(ブルアカ)部★503 【転載禁止】', 'なんJBLAC（ブルアカ）部★504【転載禁止】'],
      ['iPhone 16 Pro 総合スレ Part99', 'ｉＰｈｏｎｅ　１６　Ｐｒｏ総合スレ　Ｐａｒｔ１００'],
      ['ブルアカ総合 Part100', 'ブルアカ総合 Part101 [無断転載禁止]'],
      ['雑談スレ', '雑談スレ 2'],
    ]
    for (const [a, b] of similarPairs) {
      expect(titleSimilarity(a, b), `${a} vs ${b}`).toBeGreaterThanOrEqual(
        NEXT_THREAD_SIMILARITY_THRESHOLD,
      )
    }
  })

  test('scores unrelated or empty titles below threshold', () => {
    const unrelatedPairs = [
      ['【ブルアカ】ブルーアーカイブ -Blue Archive- Part5843', '【原神】Genshin Impact Part5844'],
      ['iPhone 総合スレ Part10', 'Android 総合スレ Part11'],
      ['ゲーム雑談スレ 1', 'アニメ雑談スレ 2'],
      ['プログラミング質問スレ Part5', '料理レシピ共有スレ Part6'],
      ['', 'テストスレ Part2'],
      ['テストスレ Part1', ''],
      ['12345', '12346'],
    ]
    for (const [a, b] of unrelatedPairs) {
      expect(titleSimilarity(a, b), `${a} vs ${b}`).toBeLessThan(NEXT_THREAD_SIMILARITY_THRESHOLD)
    }
  })

  test('isNextThreadCandidate requires unregistered, distinct thread, non-empty titles, and similarity >= threshold', () => {
    const currentThread = { server: 'egg', board: 'applism', thread_id: '100' }
    const nextThread = { server: 'egg', board: 'applism', thread_id: '101' }

    expect(isSameThread(currentThread, { ...currentThread })).toBe(true)
    expect(isSameThread(currentThread, nextThread)).toBe(false)

    expect(
      isNextThreadCandidate({
        currentThread,
        targetThread: nextThread,
        currentTitle: 'ブルアカ総合 Part10',
        targetTitle: 'ブルアカ総合 Part11',
        alreadyFavorite: false,
      }),
    ).toBe(true)

    expect(
      isNextThreadCandidate({
        currentThread,
        targetThread: nextThread,
        currentTitle: 'ブルアカ総合 Part10',
        targetTitle: 'ブルアカ総合 Part11',
        alreadyFavorite: true,
      }),
    ).toBe(false)

    expect(
      isNextThreadCandidate({
        currentThread,
        targetThread: currentThread,
        currentTitle: 'ブルアカ総合 Part10',
        targetTitle: 'ブルアカ総合 Part10',
        alreadyFavorite: false,
      }),
    ).toBe(false)

    expect(
      isNextThreadCandidate({
        currentThread,
        targetThread: nextThread,
        currentTitle: 'ブルアカ総合 Part10',
        targetTitle: '',
        alreadyFavorite: false,
      }),
    ).toBe(false)

    expect(
      isNextThreadCandidate({
        currentThread,
        targetThread: nextThread,
        currentTitle: 'ブルアカ総合 Part10',
        targetTitle: '全く別の雑談スレ Part1',
        alreadyFavorite: false,
      }),
    ).toBe(false)
  })
})
