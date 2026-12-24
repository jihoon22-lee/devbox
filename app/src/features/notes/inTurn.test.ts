import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { inTurn } from "./inTurn";

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

/** A text that changes, and what was sent of it. Each answer comes when the test gives it. */
function sending() {
  const sent: string[] = [];
  const answers: (() => void)[] = [];
  let text = "";
  const turn = inTurn(250, () => {
    sent.push(text);
    return new Promise<void>((done) => answers.push(done));
  });
  return {
    sent,
    change(next: string) {
      text = next;
      turn.changed();
    },
    async answer(index: number) {
      answers[index]?.();
      await vi.advanceTimersByTimeAsync(0);
    },
  };
}

test("an answer that comes while a newer change still rests sends the newest text once", async () => {
  const { sent, change, answer } = sending();
  change("A");
  await vi.advanceTimersByTimeAsync(250);
  change("B");
  await vi.advanceTimersByTimeAsync(250);
  change("C");
  await answer(0);
  expect(sent).toEqual(["A", "C"]);
  await vi.advanceTimersByTimeAsync(250);
  await answer(1);
  await vi.advanceTimersByTimeAsync(1000);
  expect(sent).toEqual(["A", "C"]);
});

test("a change during a request is sent after its answer and its own rest", async () => {
  const { sent, change, answer } = sending();
  change("A");
  await vi.advanceTimersByTimeAsync(250);
  change("B");
  await answer(0);
  expect(sent).toEqual(["A"]);
  await vi.advanceTimersByTimeAsync(250);
  expect(sent).toEqual(["A", "B"]);
});
