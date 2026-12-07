// thread-url.js — 5ch thread URL parsing and next-thread title similarity helpers.

const FIVECH_HOST_RE = /^([a-z0-9_-]+)\.5ch\.(?:io|net)$/i
const SEGMENT_RE = /^[a-zA-Z0-9_-]+$/
const THREAD_ID_RE = /^[0-9]+$/

/**
 * Minimum normalized title similarity (0..1) to offer "次スレとして登録".
 * Combines multiset bigram Dice and normalized Levenshtein distance after NFKC,
 * case folding, whitespace stripping, and sequential number collapsing.
 */
export const NEXT_THREAD_SIMILARITY_THRESHOLD = 0.62

function normalizeScheme(rawUrl) {
  const trimmed = rawUrl.trim()
  if (/^ttps:\/\//i.test(trimmed)) return 'https://' + trimmed.slice('ttps://'.length)
  if (/^ttp:\/\//i.test(trimmed)) return 'http://' + trimmed.slice('ttp://'.length)
  return trimmed
}

/**
 * Parses a 5ch thread URL (5ch.io / 5ch.net, read.cgi or short form, http/https/ttp/ttps).
 * Returns `{ server, board, thread_id, href, canonicalUrl }` or `null`.
 */
export function parseFivechThreadUrl(rawUrl) {
  if (typeof rawUrl !== 'string' || !rawUrl.trim()) return null
  const href = normalizeScheme(rawUrl)

  let parsed
  try {
    parsed = new URL(href)
  } catch {
    return null
  }

  if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') return null
  if (parsed.port || parsed.username || parsed.password) return null

  const hostMatch = FIVECH_HOST_RE.exec(parsed.hostname)
  if (!hostMatch) return null
  const server = hostMatch[1]

  const segments = parsed.pathname.split('/').filter(Boolean)
  let board
  let threadId
  if (segments[0] === 'test' && segments[1] === 'read.cgi') {
    board = segments[2]
    threadId = segments[3]
  } else {
    board = segments[0]
    threadId = segments[1]
  }

  if (!board || !threadId) return null
  if (!SEGMENT_RE.test(server) || !SEGMENT_RE.test(board) || !THREAD_ID_RE.test(threadId)) {
    return null
  }

  return {
    server,
    board,
    thread_id: threadId,
    href,
    canonicalUrl: `https://${server}.5ch.io/test/read.cgi/${board}/${threadId}/`,
  }
}

/** Returns true when two thread references identify the same (server, board, thread_id). */
export function isSameThread(a, b) {
  return Boolean(
    a && b && a.server === b.server && a.board === b.board && a.thread_id === b.thread_id,
  )
}

/**
 * Normalizes a thread title for similarity comparison:
 * NFKC width/compatibility folding, lowercasing, whitespace removal, and
 * collapsing digit runs to `#` so Part/serial increments do not penalize matches.
 * Titles consisting solely of digits/whitespace return `''` to prevent false matches.
 */
export function normalizeTitleForSimilarity(title) {
  if (typeof title !== 'string') return ''
  const collapsed = title.normalize('NFKC').toLowerCase().replace(/\s+/g, '').replace(/\d+/g, '#')
  if (!collapsed.replace(/#/g, '')) return ''
  return collapsed
}

function bigramDice(charsA, charsB) {
  if (charsA.length < 2 || charsB.length < 2) return 0
  const counts = new Map()
  for (let i = 0; i < charsA.length - 1; i++) {
    const gram = charsA[i] + charsA[i + 1]
    counts.set(gram, (counts.get(gram) ?? 0) + 1)
  }
  let shared = 0
  for (let i = 0; i < charsB.length - 1; i++) {
    const gram = charsB[i] + charsB[i + 1]
    const n = counts.get(gram) ?? 0
    if (n > 0) {
      shared++
      counts.set(gram, n - 1)
    }
  }
  return (2 * shared) / (charsA.length - 1 + (charsB.length - 1))
}

function levenshtein(charsA, charsB) {
  const m = charsA.length
  const n = charsB.length
  let prev = Array.from({ length: n + 1 }, (_, j) => j)
  let curr = new Array(n + 1)
  for (let i = 1; i <= m; i++) {
    curr[0] = i
    for (let j = 1; j <= n; j++) {
      const cost = charsA[i - 1] === charsB[j - 1] ? 0 : 1
      curr[j] = Math.min(prev[j] + 1, curr[j - 1] + 1, prev[j - 1] + cost)
    }
    ;[prev, curr] = [curr, prev]
  }
  return prev[n]
}

/**
 * Computes normalized character similarity in [0, 1] between two thread titles.
 */
export function titleSimilarity(a, b) {
  const na = normalizeTitleForSimilarity(a)
  const nb = normalizeTitleForSimilarity(b)
  if (!na || !nb) return 0
  if (na === nb) return 1

  const charsA = [...na]
  const charsB = [...nb]
  const dice = bigramDice(charsA, charsB)
  const levSim = 1 - levenshtein(charsA, charsB) / Math.max(charsA.length, charsB.length)
  return (dice + levSim) / 2
}

/**
 * Returns true only when the target URL is an unregistered, distinct thread whose
 * title closely matches the currently viewed thread's title.
 */
export function isNextThreadCandidate({
  currentThread,
  targetThread,
  currentTitle,
  targetTitle,
  alreadyFavorite,
}) {
  if (alreadyFavorite) return false
  if (isSameThread(currentThread, targetThread)) return false
  if (!currentTitle || !targetTitle) return false
  return titleSimilarity(currentTitle, targetTitle) >= NEXT_THREAD_SIMILARITY_THRESHOLD
}
