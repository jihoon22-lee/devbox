import { act, renderHook, waitFor } from "@testing-library/react";
import { ProjectWire } from "../../projects/test-wire";
import { rpcWrapper } from "../chat/testing";
import { entry, historyOf, page } from "./test-history";
import { type HistoryAsk, useHistory } from "./useHistory";

const everything: HistoryAsk = { text: "", profile: "", place: "" };

async function mounted(ask: Partial<HistoryAsk> = {}) {
  const wire = new ProjectWire();
  const view = renderHook((next: HistoryAsk) => useHistory(next), {
    initialProps: { ...everything, ...ask },
    wrapper: rpcWrapper(wire),
  });
  const history = historyOf(wire);
  await history.asked(1);
  const now = () => view.result.current;
  return {
    ...history,
    wire,
    now,
    ids: () => now().rows.map((row) => row.id),
    ask: (next: Partial<HistoryAsk>) => view.rerender({ ...everything, ...next }),
  };
}

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllEnvs();
});

test("asks with nothing but what was chosen", async () => {
  const { params, asked, ask, reply, now } = await mounted();
  expect(params()).toEqual([{ text: "" }]);
  expect(now().busy).toBe(true);
  await reply(page([entry("1")]));
  expect(now().busy).toBe(false);
  ask({ text: "  빌드 오류 ", profile: "codex", place: "project:a" });
  await asked(2);
  expect(params()[1]).toEqual({ text: "빌드 오류", profile: "codex", place: { kind: "project", projectId: "a" } });
  ask({ place: "unlinked" });
  await asked(3);
  expect(params()[2]).toEqual({ text: "", place: { kind: "unlinked" } });
});

test("dates_are_of_this_computer", async () => {
  vi.stubEnv("TZ", "Asia/Seoul");
  const { params } = await mounted({ from: "2026-12-23", to: "2026-12-23" });
  const { fromMs, toMs } = params()[0] as { fromMs: number; toMs: number };
  const closed = new Date(2026, 11, 23, 23, 30).getTime();
  expect(new Date(closed).toISOString()).toBe("2026-12-23T14:30:00.000Z");
  expect(fromMs <= closed && closed < toMs).toBe(true);
  expect([fromMs, toMs]).toEqual([new Date(2026, 11, 23).getTime(), new Date(2026, 11, 24).getTime()]);
});

test("an_older_answer_is_dropped", async () => {
  const { wire, reads, asked, ask, reply, now, ids } = await mounted();
  await reply(page([entry("1"), entry("2")]));
  ask({ text: "가" });
  await asked(2);
  // The rows of the question before stay until the new ones are here.
  expect(ids()).toEqual(["1", "2"]);
  expect(now()).toMatchObject({ busy: true, more: false });
  ask({ text: "가나" });
  await asked(3);
  const late = reads()[1]!.id;
  await act(async () => wire.deliver({ type: "response", id: late, result: page([entry("old")]) }));
  expect(ids()).toEqual(["1", "2"]);
  await reply(page([entry("new")]));
  expect(ids()).toEqual(["new"]);
  expect(now().busy).toBe(false);
  await act(async () => wire.deliver({ type: "response", id: late, result: page([entry("old")]) }));
  expect(ids()).toEqual(["new"]);
});

test("a page without a row reads on by itself, and a page is read once", async () => {
  const { params, asked, reply, now, ids } = await mounted({ text: "가" });
  await reply(page([], { next: "c1" }));
  await asked(2);
  expect(params()[1]).toEqual({ text: "가", cursor: "c1" });
  expect(now()).toMatchObject({ rows: [], busy: true });
  await reply(page([entry("1")], { next: "c2" }));
  expect(ids()).toEqual(["1"]);
  expect(now().more).toBe(true);
  act(() => {
    now().loadMore();
    now().loadMore();
  });
  await asked(3);
  expect(params()[2]).toEqual({ text: "가", cursor: "c2" });
  expect(now()).toMatchObject({ more: false, busy: false });
  await reply(page([entry("2")]));
  expect(ids()).toEqual(["1", "2"]);
  expect(now().more).toBe(false);
});

test("rows_neither_vanish_nor_repeat", async () => {
  const { params, asked, reply, now, ids, say } = await mounted();
  const rows = Array.from({ length: 60 }, (_, i) => entry(`${i}`, { closedMs: 1000 - i }));
  await reply(page(rows.slice(0, 30), { next: "after 29" }));
  act(() => now().loadMore());
  await asked(2);
  await reply(page(rows.slice(30)));
  expect(ids()).toEqual(rows.map((row) => row.id));
  // One is closed, one is deleted, in another window.
  const next = [entry("new", { closedMs: 2000 }), ...rows.filter((row) => row.id !== "40")];
  await say("agents.changed");
  await say("agents.history_deleted");
  await asked(3);
  await reply(page(next.slice(0, 30), { next: "after 28" }));
  await asked(4);
  expect(params()[3]).toEqual({ text: "", cursor: "after 28" });
  // Not half new: the row that the new one pushed out of the first page would be missing.
  expect(ids()).toEqual(rows.map((row) => row.id));
  await reply(page(next.slice(30)));
  // The deletion came while the pages were being read: they are read once more.
  await asked(5);
  await reply(page(next.slice(0, 30), { next: "after 28" }));
  await asked(6);
  await reply(page(next.slice(30)));
  expect(ids()).toEqual(next.map((row) => row.id));
  expect(new Set(ids()).size).toBe(60);
  await act(async () => {});
  expect(params()).toHaveLength(6);
});

test("a task that moved between two pages is shown once", async () => {
  const { asked, reply, now, ids } = await mounted();
  await reply(page([entry("1"), entry("2")], { next: "c" }));
  act(() => now().loadMore());
  await asked(2);
  await reply(page([entry("2"), entry("3")]));
  expect(ids()).toEqual(["1", "2", "3"]);
});

test("a stream of changes does not keep a long list from being read", async () => {
  const { asked, reply, now, ids, say, params } = await mounted();
  await reply(page([entry("1")], { next: "c" }));
  act(() => now().loadMore());
  await asked(2);
  await reply(page([entry("2")]));
  await say("agents.changed", "2");
  await asked(3);
  await say("agents.changed", "3");
  await reply(page([entry("new")], { next: "c" }));
  await asked(4);
  await say("agents.changed", "4");
  expect(params()[3]).toEqual({ text: "", cursor: "c" });
  await reply(page([entry("1")]));
  expect(ids()).toEqual(["new", "1"]);
  // Both changes that came meanwhile are one more reading.
  await asked(5);
});

test("while the past is being prepared it is asked again every three seconds", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  const { reads, asked, reply, now } = await mounted({ text: "가" });
  await reply(page([entry("1")], { filling: true }));
  expect(now()).toMatchObject({ filling: true, busy: false });
  await act(() => vi.advanceTimersByTimeAsync(2900));
  expect(reads()).toHaveLength(1);
  await act(() => vi.advanceTimersByTimeAsync(200));
  await asked(2);
  expect(now().rows).toHaveLength(1);
  await reply(page([entry("1"), entry("2")]));
  expect(now()).toMatchObject({ filling: false });
  await act(() => vi.advanceTimersByTimeAsync(7000));
  expect(reads()).toHaveLength(2);
});

test("a page that was not read is asked for again alone, and the rows stay", async () => {
  const { params, asked, reply, fail, now, ids } = await mounted();
  await reply(page([entry("1")], { next: "c" }));
  act(() => now().loadMore());
  await asked(2);
  await fail();
  expect(now().error?.code).toBe("internal");
  expect(ids()).toEqual(["1"]);
  // Not by itself: the list reached its end long ago.
  expect(now().more).toBe(false);
  act(() => now().retry());
  await asked(3);
  expect(params()[2]).toEqual({ text: "", cursor: "c" });
  await reply(page([entry("2")]));
  expect(ids()).toEqual(["1", "2"]);
  expect(now().error).toBeUndefined();
});

test("a question that failed shows no rows of another one", async () => {
  const { asked, ask, reply, fail, now, ids } = await mounted();
  await reply(page([entry("1")]));
  ask({ text: "가" });
  await asked(2);
  await fail();
  expect(now()).toMatchObject({ rows: [], busy: false, answered: undefined });
  expect(now().error?.code).toBe("internal");
  act(() => now().retry());
  await asked(3);
  await reply(page([entry("2")]));
  expect(ids()).toEqual(["2"]);
  await waitFor(() => expect(now().answered?.text).toBe("가"));
});
