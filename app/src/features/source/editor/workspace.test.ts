import { beforeEach, expect, test } from "vitest";
import { keyId } from "../../documents/offlineJournal";
import { setWorkspaceEnabled } from "../../projects/workspace";
import { readFileTabs } from "./workspace";

const root = "project:p";
const key = (path: string) => ({ root, path });
const save = (tabs: unknown[], group = 0) =>
  localStorage.setItem("devbox.workspace.v1.files.p", JSON.stringify({ at: 1, data: { group, tabs } }));
beforeEach(() => {
  localStorage.clear();
  setWorkspaceEnabled(true);
});

test("reads both groups, their active files and their order", () => {
  save(
    [
      { path: "a.ts", group: 0, pinned: true, active: true },
      { path: "c.ts", group: 0, pinned: true, active: false },
      { path: "b.ts", group: 1, pinned: true, active: true },
    ],
    1,
  );
  const layout = readFileTabs(root);
  expect(layout.tabs.map((tab) => tab.key)).toEqual([key("a.ts"), key("c.ts"), key("b.ts")]);
  expect(layout.active).toEqual(["a.ts", "b.ts"].map((path) => keyId(key(path))));
  expect(layout.group).toBe(1);
});

test("reject malformed, duplicate and traversal entries and bind paths to the current root", () => {
  const tabs = [
    "../file",
    ".git/config",
    String.raw`C:\outside`,
    "/abs",
    "x\u0000.ts",
    ".trash/deleted",
    "ok.ts",
    "ok.ts",
    "second.ts",
  ].map((path) => ({ root: "project:other", path, group: 1, active: true, pinned: false, text: "private" }));
  save([null, "bad", ...tabs], 7);
  const layout = readFileTabs(root);
  expect(layout.tabs.map((tab) => tab.key)).toEqual([key("ok.ts"), key("second.ts")]);
  expect(layout.tabs.filter((t) => !t.pinned)).toHaveLength(1);
  expect(layout.group).toBe(1);
  expect(layout.active[1]).toBe(layout.tabs[0]!.id);
});

test("at most 64 tabs are read", () => {
  save(Array.from({ length: 90 }, (_, i) => ({ path: `f${i}`, group: 0, pinned: true })));
  expect(readFileTabs(root).tabs).toHaveLength(64);
  expect(readFileTabs("project:other").tabs).toHaveLength(0);
});

test("view metadata is numeric, finite and cannot carry extra fields", () => {
  const views = [
    { head: -1, top: 0, left: 0 },
    { head: 1, top: "4", left: 1 },
    { head: 3, top: 0, left: 1e12 },
    { head: 7, top: 3, left: 1, text: "private" },
  ];
  save(views.map((view, i) => ({ path: String(i), group: 0, pinned: true, view })));
  expect(readFileTabs(root).tabs.map((t) => t.view)).toEqual([
    undefined,
    undefined,
    undefined,
    { head: 7, top: 3, left: 1 },
  ]);
});
