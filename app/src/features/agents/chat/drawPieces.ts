// When the pieces of growing answers are drawn. All conversations of a window share it: one drawing for four of them
// lays the page out once and not four times, and what is typed goes before them.

/** After a letter the page stays free for so long: most often the next one comes in this time. */
const TYPING = 100;
/** Who types on and on sees the answers grow as well: a piece waits no longer than this for a pause. */
const LATEST = 300;
/** Someone types: the conversations are drawn one after the other, so that a letter waits for one of them at most. */
const TYPES = 1000;

/** What is to be drawn, the one that waits longest first, and since when. */
const waiting = new Map<() => void, number>();
/** Takes the timer or the frame back that will draw them. */
let stop: (() => void) | undefined;
let typed = Number.NEGATIVE_INFINITY;

// A terminal takes the key and lets no input come of it; a step of a composition may come without a key.
for (const event of ["keydown", "input"])
  window.addEventListener(
    event,
    () => {
      typed = performance.now();
    },
    { capture: true, passive: true },
  );

function wait() {
  const [since = 0] = waiting.values();
  return Math.min(typed + TYPING, since + LATEST) - performance.now();
}

/** `gave`: the frame before went to a letter. This one does not, or a key that is held would stop the pieces. */
function arm(gave = false) {
  const ms = wait();
  if (ms > 0) {
    const timer = setTimeout(() => arm(), ms);
    stop = () => clearTimeout(timer);
    return;
  }
  const before = typed;
  const asked = requestAnimationFrame(() => {
    // A letter came since: this frame is its own.
    if (typed !== before && !gave) return arm(true);
    stop = undefined;
    const all = [...waiting.keys()];
    try {
      for (const draw of performance.now() - typed < TYPES ? all.slice(0, 1) : all) {
        waiting.delete(draw);
        draw();
      }
    } finally {
      // Also when one of them threw: the others are drawn in the next frame.
      if (waiting.size && !stop) arm();
    }
  });
  stop = () => cancelAnimationFrame(asked);
}

/** Runs `draw` in one of the next frames, once however often it was asked for. Gives what takes it back. */
export function drawPieces(draw: () => void): () => void {
  if (!waiting.has(draw)) waiting.set(draw, performance.now());
  if (!stop) arm();
  return () => {
    if (!waiting.delete(draw) || waiting.size) return;
    stop?.();
    stop = undefined;
  };
}
