import { drawPieces } from "./drawPieces";

/** What the drawings took, which no timer sees. Each test begins long after the one before. */
let took = 0;
beforeEach(() => {
  vi.useFakeTimers({
    toFake: ["setTimeout", "clearTimeout", "requestAnimationFrame", "cancelAnimationFrame", "performance"],
  });
  const now = performance.now.bind(performance);
  took += 100_000;
  vi.spyOn(performance, "now").mockImplementation(() => now() + took);
});
afterEach(() => {
  // Leaves nothing that waits to the next test.
  vi.advanceTimersByTime(1000);
  vi.restoreAllMocks();
  vi.useRealTimers();
  document.body.replaceChildren();
});

const FRAME = 16;
const type = (event: Event = new InputEvent("input", { bubbles: true })) =>
  document.body.appendChild(document.createElement("textarea")).dispatchEvent(event);
/** Conversations, and the times at which each was drawn. */
const conversations = (count: number, cost = 0) =>
  Array.from({ length: count }, () => {
    const drawn: number[] = [];
    const draw = () => {
      drawn.push(performance.now());
      took += cost;
    };
    return { drawn, draw };
  });
/** A piece for each every 50 ms, as the daemon sends them. */
function pieces(all: { draw: () => void }[], ms: number, meanwhile = () => {}) {
  for (let at = 0; at < ms; at += 50) {
    for (const { draw } of all) drawPieces(draw);
    meanwhile();
    vi.advanceTimersByTime(50);
  }
}

it("all_conversations_are_drawn_in_one_frame", () => {
  const all = conversations(4);
  for (const { draw } of all) {
    drawPieces(draw);
    drawPieces(draw);
  }
  expect(all.flatMap(({ drawn }) => drawn)).toEqual([]);
  vi.advanceTimersByTime(FRAME);
  expect(all.map(({ drawn }) => drawn.length)).toEqual([1, 1, 1, 1]);
  expect(new Set(all.flatMap(({ drawn }) => drawn)).size).toBe(1);
});

it("commits one idle conversation before the next paint, leaving a later update to a frame", async () => {
  const [one] = conversations(1);
  drawPieces(one!.draw);
  drawPieces(one!.draw);
  expect(one!.drawn).toEqual([]);
  await Promise.resolve();
  expect(one!.drawn).toHaveLength(1);
  drawPieces(one!.draw);
  await Promise.resolve();
  expect(one!.drawn).toHaveLength(1);
  vi.advanceTimersByTime(FRAME);
  expect(one!.drawn).toHaveLength(2);
  expect(vi.getTimerCount()).toBe(0);
});

it("still gives keys, simultaneous answers and cancellation priority over an early drawing", async () => {
  const [one, other] = conversations(2);
  drawPieces(one!.draw)();
  await Promise.resolve();
  expect(one!.drawn).toEqual([]);
  drawPieces(one!.draw);
  const close = drawPieces(other!.draw);
  await Promise.resolve();
  expect([one!.drawn, other!.drawn]).toEqual([[], []]);
  close();
  type();
  await Promise.resolve();
  vi.advanceTimersByTime(99);
  expect([one!.drawn, other!.drawn]).toEqual([[], []]);
  vi.advanceTimersByTime(FRAME + 1);
  expect(one!.drawn).toHaveLength(1);
  drawPieces(one!.draw);
  await Promise.resolve();
  expect(one!.drawn).toHaveLength(1);
});

it.each([0, 20])("does not reenter the scheduler on an early drawing costing %i ms", async (cost) => {
  const [other] = conversations(1);
  drawPieces(() => {
    took += cost;
    drawPieces(other!.draw);
  });
  await Promise.resolve();
  await Promise.resolve();
  expect(other!.drawn).toHaveLength(0);
  vi.advanceTimersByTime(FRAME);
  expect(other!.drawn).toHaveLength(1);
});

it("does not spend a postponed answer's budget until the next frame", async () => {
  const [other] = conversations(1);
  drawPieces(() => {
    took += 20;
  });
  drawPieces(other!.draw);
  vi.advanceTimersByTime(FRAME);
  await Promise.resolve();
  expect(other!.drawn).toEqual([]);
  vi.advanceTimersByTime(FRAME);
  expect(other!.drawn).toHaveLength(1);
});

it("cannot rush a replacement when a slow callback cancels the last scheduled answer", async () => {
  const [other] = conversations(1);
  drawPieces(() => {
    took += 20;
    close();
    drawPieces(other!.draw);
  });
  const close = drawPieces(other!.draw);
  vi.advanceTimersByTime(FRAME);
  await Promise.resolve();
  expect(other!.drawn).toEqual([]);
  vi.advanceTimersByTime(FRAME);
  expect(other!.drawn).toHaveLength(1);
});

it("does not bypass the frame budget while React commits an earlier drawing", async () => {
  const [other] = conversations(1);
  drawPieces(() => {
    queueMicrotask(() => {
      took += 20;
    });
    close();
    drawPieces(other!.draw);
  });
  const close = drawPieces(other!.draw);
  vi.advanceTimersByTime(FRAME);
  await Promise.resolve();
  expect(other!.drawn).toEqual([]);
  vi.advanceTimersByTime(FRAME);
  expect(other!.drawn).toHaveLength(1);
});

it.each([
  ["a letter", () => new InputEvent("input", { bubbles: true })],
  ["a key of a terminal", () => new KeyboardEvent("keydown", { key: "a", bubbles: true })],
])("%s_goes_before_the_pieces", (_, event) => {
  const [one] = conversations(1);
  drawPieces(one!.draw);
  // Also when the frame was asked for already.
  type(event());
  vi.advanceTimersByTime(99);
  expect(one!.drawn).toEqual([]);
  vi.advanceTimersByTime(1 + FRAME);
  expect(one!.drawn).toHaveLength(1);
});

it("who_types_waits_for_one_conversation_at_most", () => {
  const all = conversations(4);
  const drawn = () => all.map((each) => each.drawn.length).join("");
  type();
  for (const { draw } of all) drawPieces(draw);
  vi.advanceTimersByTime(100);
  const seen = [drawn()];
  const frames = (count: number) => {
    for (let n = 0; n < count; n++) {
      vi.advanceTimersByTime(FRAME);
      if (seen.at(-1) !== drawn()) seen.push(drawn());
    }
  };
  frames(2);
  expect(seen).toEqual(["0000", "1000", "1100"]);
  // A letter has its frame alone, and a pause after it.
  type();
  frames(6);
  expect(drawn()).toBe("1100");
  frames(3);
  expect(seen.slice(3)).toEqual(["1110", "1111"]);
});

it("pieces_are_drawn_a_few_times_a_second_while_someone_types", () => {
  const all = conversations(4);
  const from = performance.now();
  pieces(all, 3000, () => type());
  for (const { drawn } of all) {
    expect(drawn.length).toBeGreaterThanOrEqual(8);
    expect(drawn.length).toBeLessThanOrEqual(10);
    // One after the other, with the frames of two letters between.
    expect(drawn[0]! - from).toBeLessThanOrEqual(300 + 6 * FRAME);
  }
  // Without a letter each piece is drawn as it comes.
  vi.advanceTimersByTime(1000);
  for (const { drawn } of all) drawn.length = 0;
  pieces(all, 1000);
  expect(all[0]!.drawn).toHaveLength(20);
});

it("a_letter_in_every_frame_does_not_stop_the_pieces", () => {
  const all = conversations(4);
  for (const { draw } of all) drawPieces(draw);
  // A key that is held, on frames that are slower than its repeat.
  for (let at = 0; at < 300 + 9 * FRAME; at += FRAME) {
    type();
    vi.advanceTimersByTime(FRAME);
  }
  expect(all.map(({ drawn }) => drawn.length)).toEqual([1, 1, 1, 1]);
});

it("while_nobody_types_every_piece_is_drawn_as_it_comes_however_long_a_drawing_takes", () => {
  const [slow] = conversations(1, 300);
  pieces([slow!], 1000);
  expect(slow!.drawn).toHaveLength(20);
});

it("a costly conversation leaves the next frame to the one waiting longest, even if it asks again", () => {
  const drawn: number[] = [];
  const request = (n: number) => {
    const draw = () => {
      drawn.push(n);
      took += 12;
      if (drawn.length <= 4) drawPieces(draw);
    };
    drawPieces(draw);
  };
  for (let n = 0; n < 4; n++) request(n);
  const counts: number[] = [];
  for (let frame = 0; frame < 8; frame++) {
    vi.advanceTimersByTime(FRAME);
    counts.push(drawn.length);
  }
  expect(counts).toEqual([1, 2, 3, 4, 5, 6, 7, 8]);
  expect(drawn).toEqual([0, 1, 2, 3, 0, 1, 2, 3]);
  expect(vi.getTimerCount()).toBe(0);
});

it("counts the time spent rendering between the frame callbacks", () => {
  const all = conversations(4);
  drawPieces(all[0]!.draw);
  // As with an external store: drawing can happen after publishing has returned.
  requestAnimationFrame(() => {
    took += 12;
  });
  for (const { draw } of all.slice(1)) drawPieces(draw);
  vi.advanceTimersByTime(FRAME);
  expect(all.map(({ drawn }) => drawn.length)).toEqual([1, 0, 0, 0]);
  vi.advanceTimersByTime(FRAME);
  expect(all.map(({ drawn }) => drawn.length)).toEqual([1, 1, 1, 1]);
});

it("a key during the first drawing goes before the remaining pieces", () => {
  const [one] = conversations(1);
  drawPieces(() => type());
  drawPieces(one!.draw);
  vi.advanceTimersByTime(FRAME + 99);
  expect(one!.drawn).toHaveLength(0);
  vi.advanceTimersByTime(1 + FRAME);
  expect(one!.drawn).toHaveLength(1);
});

it("closing another conversation during a drawing cancels its pending frame", () => {
  const [one, other] = conversations(2);
  drawPieces(() => close());
  const close = drawPieces(one!.draw);
  drawPieces(other!.draw);
  vi.advanceTimersByTime(FRAME);
  expect([one!.drawn.length, other!.drawn.length]).toEqual([0, 1]);
  expect(vi.getTimerCount()).toBe(0);
});

it("a cancelled drawing cannot take or cancel a new request for the same conversation", () => {
  const [one] = conversations(1);
  drawPieces(() => {
    close();
    drawPieces(one!.draw);
    close();
  });
  const close = drawPieces(one!.draw);
  vi.advanceTimersByTime(FRAME);
  expect(one!.drawn).toHaveLength(0);
  vi.advanceTimersByTime(FRAME);
  expect(one!.drawn).toHaveLength(1);
  expect(vi.getTimerCount()).toBe(0);
});

it("a drawing that throws holds up no other one, and its error comes out", () => {
  const [one, other, last] = conversations(3);
  drawPieces(one!.draw);
  drawPieces(() => {
    throw new Error("broken");
  });
  drawPieces(other!.draw);
  drawPieces(last!.draw);
  expect(() => vi.advanceTimersByTime(FRAME)).toThrow("broken");
  vi.advanceTimersByTime(FRAME);
  expect([one, other, last].map((each) => each!.drawn.length)).toEqual([1, 1, 1]);
  // It is not tried again by itself.
  expect(vi.getTimerCount()).toBe(0);
});

it("a conversation that was closed is not drawn", () => {
  const [one, other] = conversations(2);
  const cancel = drawPieces(one!.draw);
  drawPieces(other!.draw);
  cancel();
  vi.advanceTimersByTime(FRAME);
  expect([one!.drawn.length, other!.drawn.length]).toEqual([0, 1]);
  vi.advanceTimersByTime(FRAME);
  expect(vi.getTimerCount()).toBe(0);
  // Nothing is left behind when none waits any more, neither a frame nor the pause after a letter.
  drawPieces(one!.draw)();
  type();
  drawPieces(one!.draw)();
  expect(vi.getTimerCount()).toBe(0);
});
