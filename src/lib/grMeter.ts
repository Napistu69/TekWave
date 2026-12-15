/** How far the gain-reduction bar is drawn (dB). While playing it follows the engine, holds the
 * deepest reading and eases back; the moment playback stops it is 0, so a stopped project never
 * shows a stale reduction. */
export function nextGrShown(prev: number, db: number, live: boolean): number {
  if (!live) return 0;
  const reading = Number.isFinite(db) ? db : 0;
  const v = Math.max(reading, Number.isFinite(prev) ? prev * 0.85 : 0);
  return v < 0.05 ? 0 : v;
}
