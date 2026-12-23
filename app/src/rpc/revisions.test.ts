import { shareTerminalLive } from "./revisions";

const row = { id: "t1", alive: true, command: "bash", currentPath: "/old" };

test("the same revision accepts a changed or vanished shell folder", () => {
  const cached = { rev: "5", items: [row] };
  expect(shareTerminalLive(cached, { rev: "5", items: [{ ...row }] })).toBe(cached);
  expect(shareTerminalLive(cached, { rev: "5", items: [{ ...row, currentPath: "/new" }] })).toEqual({
    rev: "5",
    items: [{ ...row, currentPath: "/new" }],
  });
  const ended = { id: "t1", alive: false, command: "bash" };
  expect(shareTerminalLive(cached, { rev: "5", items: [ended] })).toStrictEqual({ rev: "5", items: [ended] });
});
