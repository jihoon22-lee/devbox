import { vi } from "vitest";
import { PACE_MS, pacer } from "./paced";

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

const wait = (ms: number) => vi.advanceTimersByTimeAsync(ms);

/** Reads that take `ms`, with the order of changes and read starts and the most that ran at once. */
function reads(ms = 0, fail = false) {
  const log: ("change" | "read")[] = [];
  const seen = { running: 0, most: 0 };
  const read = vi.fn(async () => {
    log.push("read");
    seen.most = Math.max(seen.most, ++seen.running);
    await new Promise((done) => setTimeout(done, ms));
    seen.running--;
    if (fail) throw new Error("read failed");
  });
  return { read, log, seen };
}

test("twenty changes in two seconds start at most three reads, one after the last change", async () => {
  const { read, log } = reads();
  const paced = pacer(read);
  for (let i = 0; i < 20; i++) {
    log.push("change");
    paced.changed();
    if (i === 0) expect(read).toHaveBeenCalledTimes(1);
    await wait(100);
  }
  await wait(PACE_MS);
  expect(read.mock.calls.length).toBeLessThanOrEqual(3);
  expect(log.at(-1)).toBe("read");
});

test("changes during a slow read never overlap it and are read once after it", async () => {
  const { read, seen } = reads(2_000);
  const paced = pacer(read);
  for (let i = 0; i < 15; i++) {
    paced.changed();
    await wait(100);
  }
  expect(read).toHaveBeenCalledTimes(1);
  await wait(500);
  expect(read).toHaveBeenCalledTimes(2);
  await wait(10_000);
  expect(read).toHaveBeenCalledTimes(2);
  expect(seen.most).toBe(1);
});

test("now() does not wait for the interval, and follows a running read at once", async () => {
  const { read, seen } = reads(100);
  const paced = pacer(read);
  paced.changed();
  await wait(200);
  paced.now();
  expect(read).toHaveBeenCalledTimes(2);
  paced.now();
  expect(read).toHaveBeenCalledTimes(2);
  await wait(100);
  expect(read).toHaveBeenCalledTimes(3);
  expect(seen.most).toBe(1);
});

test("a failed read does not stop the next change from being read", async () => {
  const { read } = reads(0, true);
  const paced = pacer(read);
  paced.changed();
  await wait(PACE_MS);
  paced.changed();
  expect(read).toHaveBeenCalledTimes(2);
  await wait(PACE_MS);
});

test.each(["waiting for the interval", "running"])("nothing starts after stop() while %s", async (when) => {
  const { read } = reads(when === "running" ? 2_000 : 0);
  const paced = pacer(read);
  paced.changed();
  await wait(100);
  paced.changed();
  paced.stop();
  paced.changed();
  paced.now();
  await wait(10_000);
  expect(read).toHaveBeenCalledTimes(1);
});
