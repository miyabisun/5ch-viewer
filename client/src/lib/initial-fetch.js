/**
 * Returns whether an opened thread has no stored posts yet and should trigger
 * an immediate initial fetch (`reload` -> `getDat`).
 *
 * Threads with at least one stored post follow the zero-fetch entry model;
 * dead threads with zero posts are never auto-reloaded.
 */
export function needsInitialFetch(dat) {
  return Array.isArray(dat?.res) && dat.res.length === 0 && dat.status !== 'dead'
}
