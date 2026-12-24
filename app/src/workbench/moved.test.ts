import { homeOf, MOVED } from "./moved";

test("the runs, notes, source, terminal, tools and agents sections have moved, and each kind of target has its section", () => {
  expect([...MOVED]).toEqual(["/runs", "/notes", "/source", "/terminal", "/tools", "/agents"]);
  expect(homeOf({ kind: "terminal", id: "t" })).toBe("/terminal");
  expect(homeOf({ kind: "agent", id: "a" })).toBe("/agents");
  expect(homeOf({ kind: "document", root: "vault", path: "a.md" })).toBe("/notes");
  expect(homeOf({ kind: "document", root: "project:p", path: "a.rs" })).toBe("/source");
  expect(homeOf({ kind: "run", id: "r" })).toBe("/runs");
  expect(homeOf({ kind: "container", id: "c" })).toBe("/runs");
  expect(homeOf({ kind: "folder", session: "s" })).toBe("/terminal");
  expect(homeOf({ kind: "folder", task: "t" })).toBe("/agents");
  expect(homeOf({ kind: "source", projectId: "p" })).toBe("/source");
  expect(homeOf({ kind: "page", name: "agents-grid" })).toBe("/agents");
  expect(homeOf({ kind: "page", name: "system" })).toBe("/runs");
  expect(homeOf({ kind: "page", name: "tools" })).toBe("/tools");
  expect(homeOf({ kind: "page", name: "search" })).toBe("/search");
  expect(homeOf({ kind: "page", name: "settings" })).toBe("/settings");
});
