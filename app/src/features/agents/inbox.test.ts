import type { AttentionItem } from "../../rpc/gen/rpc";
import { deferredEvent, deferUntil, withInbox } from "./inbox";
import { type AgentTask, attentionCount, groupByUrgency, nextWaiting } from "./model";
import { task } from "./test-fixtures";

const notice = (id: string, kind: AttentionItem["kind"], extra: Partial<AttentionItem> = {}): AttentionItem => ({
  id,
  kind,
  mark: id + "-new",
  seq: null,
  atMs: 40,
  unread: true,
  requester: null,
  request: null,
  untilMs: null,
  parentId: null,
  newsId: null,
  ...extra,
});

test("only real requests interrupt reading, independent of a task's idle or estimated state", () => {
  const rows = [
    task("idle", "idle", 1),
    task("output", "waiting", 2),
    task("result", "idle", 3),
    task("later", "waiting", 4),
    task("first", "waiting", 12),
  ];
  const shown = withInbox(
    rows,
    [
      notice("output", "estimated"),
      notice("result", "result"),
      notice("later", "request"),
      notice("first", "request", { atMs: 5 }),
    ],
    100,
  );
  const groups = groupByUrgency(shown, 100);
  expect(groups.map((g) => [g.key, g.items.map((t) => t.id)])).toEqual([
    ["attention", ["first", "later"]],
    ["result", ["result"]],
    ["estimated", ["output"]],
    ["idle", ["idle"]],
  ]);
  expect(nextWaiting(groups)).toBe("first");
  expect(nextWaiting(groups, "later")).toBe("first");
  expect(nextWaiting(groupByUrgency(shown.slice(0, 3), 100))).toBe("result");
  expect(attentionCount(shown)).toBe(3);
});

test("one child request appears once and a deferred item reappears at its deadline", () => {
  const rows = [task("a", "idle", 3), { ...task("b", "waiting", 1), delegatedBy: "a" }];
  const entry = notice("b", "request", { parentId: "a", untilMs: 60 });
  const arranged = (now: number) => withInbox(rows, [entry], now);
  expect(attentionCount(arranged(10))).toBe(0);
  expect(groupByUrgency(arranged(10), 10).some((g) => g.key === "snoozed")).toBe(true);
  expect(attentionCount(arranged(60))).toBe(1);
  expect(nextWaiting(groupByUrgency(arranged(60), 60))).toBe("b");
});

test("an older inbox must not hide a later real request or revive a closed task", () => {
  const rows: AgentTask[] = [
    { ...task("q", "waiting", 30), attention: { atMs: 40, seq: 3, kind: "input", message: "question", request: 9 } },
    task("done", "closed", 3),
  ];
  const shown = withInbox(
    rows,
    [notice("q", "request", { atMs: 20, untilMs: 90, request: 7 }), notice("done", "result")],
    50,
  );
  expect(attentionCount(shown)).toBe(1);
  expect(nextWaiting(groupByUrgency(shown, 50))).toBe("q");
  expect(shown[1]?.inbox).toBeUndefined();
});

test("tomorrow uses the local calendar and a past date cannot be submitted", () => {
  const today = new Date(2027, 0, 1, 23, 45).getTime();
  expect(deferUntil("tomorrow", today)).toBe(new Date(2027, 0, 2, 9).getTime());
  expect(deferUntil("30m", today)).toBe(today + 1800000);
  expect(deferUntil("2h", today)).toBe(today + 7200000);
  expect(deferUntil("custom", today, "2027-01-01T23:30")).toBeUndefined();
});

test("a folder approval on an idle task interrupts a snoozed result from a previous snapshot", () => {
  const row: AgentTask = {
    ...task("trust", "idle", 40),
    attention: { kind: "input", message: "Please approve", atMs: 40, seq: 2 },
  };
  const shown = withInbox([row], [notice(row.id, "result", { atMs: 20, seq: 1, untilMs: 90 })], 50);
  expect(attentionCount(shown)).toBe(1);
  expect(nextWaiting(groupByUrgency(shown, 50))).toBe(row.id);
  expect(shown[0]?.inbox).toBeUndefined();
});

test("same millisecond events wake only for a different question or a failure even in idle", () => {
  const saved = notice("a", "request", { seq: 3, request: 8, untilMs: 100 });
  const repeat = { atMs: 40, state: "waiting" as const, kind: "input", seq: 3, request: 8 };
  expect(deferredEvent(saved, repeat, 50)).toBe(true);
  expect(deferredEvent(saved, { ...repeat, seq: 4 }, 50)).toBe(false);
  expect(deferredEvent(saved, { ...repeat, request: 9 }, 50)).toBe(false);
  expect(deferredEvent(saved, { atMs: 41, state: "idle", kind: "failed", seq: 4 }, 50)).toBe(false);
  expect(deferredEvent(saved, { atMs: 41, state: "idle", kind: "idle", seq: 4 }, 50)).toBe(true);
  expect(deferredEvent(saved, repeat, 100)).toBe(false);
});

test("an idle trust question is still the first response and an idle failure keeps its group", () => {
  const withTrust: AgentTask = {
    ...task("trust", "idle"),
    attention: { kind: "input", atMs: 40, seq: 8, message: "확인이 필요합니다" },
  };
  const legacy: AgentTask = {
    ...task("legacy", "idle"),
    attention: { kind: "idle", atMs: 40, seq: 9, message: "폴더의 도구 설정을 확인해야 이어 갑니다" },
  };
  const failure: AgentTask = {
    ...task("failure", "idle"),
    attention: { kind: "failed", atMs: 40, seq: 3, message: "실패" },
  };
  const tasks = withInbox(
    [withTrust, legacy, failure],
    [
      notice("trust", "request", { seq: 8 }),
      notice("legacy", "request", { seq: 9 }),
      notice("failure", "failed", { seq: 3 }),
    ],
    50,
  );
  const groups = groupByUrgency(tasks, 50);
  expect(groups.map((g) => [g.key, g.items.length])).toEqual([
    ["attention", 2],
    ["failed", 1],
  ]);
});
