// All conversations in a window share a frame while they can, and what is typed goes before them.

/** After a letter the page stays free for so long: most often the next one comes in this time. */
const TYPING = 100;
/** Who types on and on sees the answers grow as well: a piece waits no longer than this for a pause. */
const LATEST = 300;
/** Someone types: the conversations are drawn one after the other, so that a letter waits for one of them at most. */
const TYPES = 1000;
/** Leave the other half of a 60 Hz frame for layout and paint. A single drawing may take longer. */
const BUDGET = 8;
// An isolated frame can reach the store before the browser starts its paint.
// Bursts and overlapping answers still go through the shared animation frame.
const QUIET = 2 * BUDGET;

interface Piece {
  since: number;
  asked?: number;
}
interface Frame {
  before: number;
  /** The frame before went to a letter. This one does not, or a key that is held would stop the pieces. */
  gave: boolean;
  started?: number;
}

const waiting = new Map<() => void, Piece>();
let timer: ReturnType<typeof setTimeout> | undefined;
let frame: Frame | undefined;
let typed = Number.NEGATIVE_INFINITY;
let drawn = Number.NEGATIVE_INFINITY;

// A terminal takes the key and lets no input come of it; a step of a composition may come without a key.
for (const event of ["keydown", "input"])
  window.addEventListener(
    event,
    () => {
      typed = performance.now();
    },
    { capture: true, passive: true },
  );

function arm(reason: "request" | "yielded" | "resume" = "resume") {
  const [first] = waiting.values();
  if (!first || timer !== undefined || frame?.started !== undefined) return;
  if (!frame) {
    const ms = Math.min(typed + TYPING, first.since + LATEST) - performance.now();
    if (ms > 0) {
      timer = setTimeout(() => {
        timer = undefined;
        arm();
      }, ms);
      return;
    }
    frame = { before: typed, gave: reason === "yielded" };
    const now = performance.now();
    const [only] = waiting.keys();
    if (reason === "request" && waiting.size === 1 && only && now - typed >= TYPES && now - drawn >= QUIET) {
      const idle = frame;
      queueMicrotask(() => {
        if (
          frame !== idle ||
          idle.started !== undefined ||
          idle.before !== typed ||
          waiting.size !== 1 ||
          waiting.get(only) !== first ||
          document.hidden
        )
          return;
        if (first.asked !== undefined) cancelAnimationFrame(first.asked);
        take(idle, only, first);
      });
    }
  }
  // The external store can commit React's work after draw() returns. Separate callbacks in the
  // same frame let the browser run those microtasks before we decide whether another piece fits.
  const current = frame;
  for (const [draw, piece] of waiting) piece.asked ??= requestAnimationFrame(() => take(current, draw, piece));
}

function postpone(gave = false) {
  for (const piece of waiting.values()) {
    if (piece.asked !== undefined) cancelAnimationFrame(piece.asked);
    piece.asked = undefined;
  }
  frame = undefined;
  arm(gave ? "yielded" : "resume");
}

function advance() {
  const [first] = waiting.values();
  if (first?.asked !== undefined) return;
  // New requests made while drawing go to the end and begin in the next frame.
  frame = undefined;
  arm();
}

function take(current: Frame, draw: () => void, piece: Piece) {
  if (frame !== current || waiting.get(draw) !== piece) return;
  const now = performance.now();
  if (current.started === undefined) {
    if (current.before !== typed && !current.gave) return postpone(true);
    current.started = now;
  } else if (now - current.started >= BUDGET || now - typed < TYPES) return postpone();
  waiting.delete(draw);
  // Cancelling the last waiting piece during draw() can clear frame. Even
  // then, a replacement must not get an early turn in this same paint.
  drawn = Number.POSITIVE_INFINITY;
  try {
    draw();
  } catch (error) {
    postpone();
    throw error;
  } finally {
    drawn = performance.now();
  }
  advance();
}

/** Runs `draw` in one of the next frames, once however often it was asked for. Gives what takes it back. */
export function drawPieces(draw: () => void): () => void {
  const piece: Piece = waiting.get(draw) ?? { since: performance.now() };
  if (!waiting.has(draw)) {
    waiting.set(draw, piece);
    arm("request");
  }
  return () => {
    if (waiting.get(draw) !== piece) return;
    waiting.delete(draw);
    if (piece.asked !== undefined) cancelAnimationFrame(piece.asked);
    if (!waiting.size) {
      clearTimeout(timer);
      timer = undefined;
    }
    advance();
  };
}
