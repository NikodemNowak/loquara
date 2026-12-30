const START = new Date(2026, 2, 12, 10, 24).getTime();
/* Enough for the meter to reach the level it hears, too few for it to grow used to it. */
const FROZEN_FRAMES = 90;

let offset = 0;

/** Fixes "now", so dates, timers and transfer rates look the same in every run. */
export function installClock(frozen: boolean) {
  const loadedAt = performance.now();
  Date.now = () => START + offset + (frozen ? 0 : performance.now() - loadedAt);
  if (frozen) stopAnimationsAfter(FROZEN_FRAMES);
}

export function advanceClock(ms: number) {
  offset += ms;
}

function stopAnimationsAfter(frames: number) {
  const request = window.requestAnimationFrame.bind(window);
  let left = frames;
  window.requestAnimationFrame = (callback) => (left-- > 0 ? request(callback) : 0);
}
