const MS_PER_CHAR = 22;
const MS_PER_ITEM = 320;
const MS_FIRST_ITEM = 90;

export function revealCount(elapsedMs: number, total: number, msPerChar = MS_PER_CHAR): number {
  if (total <= 0) return 0;
  return Math.min(total, Math.max(1, Math.floor(elapsedMs / msPerChar) + 1));
}

export function nextItemRevealDelay(alreadyShown: number, msPerItem = MS_PER_ITEM): number {
  return alreadyShown <= 0 ? MS_FIRST_ITEM : msPerItem;
}

export function startRevealText(
  full: string,
  onFrame: (shown: string) => void,
  onDone?: () => void,
): () => void {
  const chars = Array.from(full);
  let rafId = 0;
  let cancelled = false;

  if (chars.length === 0) {
    onFrame("");
    onDone?.();
    return () => {};
  }

  const started = performance.now();
  const tick = (now: number) => {
    if (cancelled) return;
    const count = revealCount(now - started, chars.length);
    onFrame(chars.slice(0, count).join(""));
    if (count < chars.length) {
      rafId = requestAnimationFrame(tick);
      return;
    }
    onDone?.();
  };
  rafId = requestAnimationFrame(tick);

  return () => {
    cancelled = true;
    cancelAnimationFrame(rafId);
  };
}
