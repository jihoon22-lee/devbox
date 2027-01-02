import type { ItemStatus, TimelineItem } from "../../../rpc/gen/rpc";
import { groupTools, rememberGroup, tailPlace } from "./toolGroups";

const output = { text: "", leftOut: 0 };
function call(position: number, name = "Read", status: ItemStatus = "done"): TimelineItem {
  return {
    position,
    turn: "g1-t1",
    atMs: position * 1200,
    open: false,
    part: 0,
    shown: null,
    body:
      name === "shell"
        ? { kind: "command", command: "ls", output, status }
        : { kind: "tool", name, input: "{}", output, status },
  };
}

test("only adjacent operations of the same kind and turn fold, and failures stay in place", () => {
  const data = [
    call(1),
    call(2, "read_file", "failed"),
    call(3),
    call(4, "Grep"),
    call(5, "webSearch"),
    call(6, "shell"),
    call(7, "shell"),
    { ...call(8), turn: "g1-t2" },
    call(9),
    call(11),
    { ...call(12), turn: null },
    { ...call(13), turn: null },
    call(14, "unknown"),
    call(15, "unknown"),
  ];
  const folded = groupTools(data, new Map());
  expect(folded.positions).toEqual([1, 2, 4, 6, 8, 9, 11, 12, 13, 14, 15]);
  expect([...folded.groups.keys()]).toEqual([1, 4, 6]);
  expect(folded.groups.get(1)?.label).toContain("읽기 3회");
  expect(folded.groups.get(1)?.label).toContain("실패 1회");
  expect(folded.groups.get(1)?.label).toContain("기록 간격 2.4초");
  expect(folded.groups.get(4)?.label).toContain("검색 2회");
  expect(folded.groups.get(6)?.label).toContain("명령 2회");
  expect(folded.folded.get(3)).toBe("");
  expect(folded.folded.has(2)).toBe(false);
});

test("work in progress, exceptional outcomes and owned controls break a group", () => {
  const data = [
    call(1),
    { ...call(2), open: true },
    call(3),
    call(4, "Read", "running"),
    call(5),
    call(6, "Read", "refused"),
    call(7),
    call(8, "Read", "stopped"),
    call(9),
    { ...call(10), own: true as const },
    call(11),
    { ...call(12), body: { kind: "answer" as const, text: "visible", questions: [] } },
    call(13),
    { ...call(14), body: { kind: "plan" as const, text: "plan" } },
    call(15),
    { ...call(16), body: { kind: "user" as const, text: "instruction" } },
    call(17),
  ];
  expect(groupTools(data, new Map()).positions).toEqual(data.map((row) => row.position));
});

test("file summaries count only confirmed distinct paths of this turn and do not invent durations", () => {
  const path = { path: "src/app.ts", change: { type: "edit" as const }, diff: "", leftOut: 0 };
  const data: TimelineItem[] = [
    call(1),
    { ...call(2), atMs: 0 },
    { ...call(3), body: { kind: "files", files: [path, path], status: "done", more: 1 } },
    { ...call(4), body: { kind: "files", files: [{ ...path, path: "other" }], status: "failed", more: 0 } },
    {
      ...call(5),
      turn: "other",
      body: { kind: "files", files: [{ ...path, path: "outside" }], status: "done", more: 0 },
    },
  ];
  const label = groupTools(data, new Map()).groups.get(1)?.label;
  expect(label).toContain("현재 불러온 변경 파일 1개 이상");
  expect(label).not.toContain("기록 간격");
});

test("an explicit opening survives older pages and a cropped head without crossing into another task", () => {
  const held = new Map<string, unknown>();
  const data = [call(2), call(3), call(4)];
  const group = groupTools(data, held).groups.get(2)!;
  rememberGroup(held, group, true);
  expect(groupTools([call(1), ...data], held).positions).toEqual([1, 2, 3, 4]);
  expect(groupTools(data.slice(1), held).positions).toEqual([3, 4]);
  expect(groupTools(data, new Map()).positions).toEqual([2]);
});

test("only a compact tail that needs earlier rows keeps the reader's larger window", () => {
  const held = Array.from({ length: 400 }, (_, i) => i + 1);
  expect(tailPlace(held, held, 395, 10)).toBe("end");
  expect(tailPlace(held, [1, 2, 3], 0, 10)).toBe(400);
  expect(tailPlace(held, [...held.slice(0, 100), 101], 95, 10)).toBe(400);
  expect(tailPlace(held, [1, ...held.slice(300)], 95, 10)).toBe("end");
});
