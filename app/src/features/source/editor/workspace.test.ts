import { afterEach, beforeEach, expect, test } from "vitest";
import { keyId } from "../../documents/offlineJournal";
import { useDocuments } from "../../documents/store";
import { setWorkspaceEnabled } from "../../projects/workspace";
import { bindSourceWorkspace, projectTabs, recordPosition, syncDocumentTabs, useSource } from "../store";
import { emptyTabs, reduceTabs } from "./tabs";
import { readFileTabs, saveFileTabs } from "./workspace";

const root = "project:p";
const key = (path: string) => ({ root, path });
const name = "devbox.workspace.v1.files.p";
let off: (() => void) | undefined;
beforeEach(() => {
  localStorage.clear();
  useSource.setState({ layouts: new Map(), locations: {} });
  setWorkspaceEnabled(true);
});
afterEach(() => {
  off?.();
  off = undefined;
  useDocuments.setState({ windowClosing: false });
});
test("only relative project paths and layout metadata survive a restart, including split order", () => {
  off = bindSourceWorkspace();
  const s = useSource.getState();
  for (const file of ["a.ts", "b.ts", "c.ts"]) s.send({ type: "open", key: key(file), pinned: true });
  s.send({ type: "move", key: key("b.ts"), group: 1, index: 0 });
  s.send({ type: "activate", root, id: keyId(key("a.ts")) });
  s.send({ type: "rename", from: key("a.ts"), to: key("renamed.ts") });
  const disk = localStorage.getItem(name)!;
  expect(JSON.parse(disk).data).toEqual({
    group: 0,
    tabs: [
      { path: "renamed.ts", group: 0, pinned: true, active: true },
      { path: "c.ts", group: 0, pinned: true, active: false },
      { path: "b.ts", group: 1, pinned: true, active: true },
    ],
  });
  useSource.setState({ layouts: new Map() });
  s.resume(root);
  const layout = projectTabs(useSource.getState(), root);
  expect(layout.active).toEqual(["renamed.ts", "b.ts"].map((path) => keyId(key(path))));
  expect(layout.tabs.every((tab) => tab.restored)).toBe(true);
  expect(Object.keys(useDocuments.getState().docs)).toHaveLength(0);
  useDocuments.setState({ windowClosing: true });
  s.resume(root);
  expect(localStorage.getItem(name)).toEqual(disk);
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
  localStorage.setItem(name, JSON.stringify({ at: 1, data: { group: 7, tabs: [null, "bad", ...tabs] } }));
  const layout = readFileTabs(root);
  expect(layout.tabs.map((tab) => tab.key)).toEqual([key("ok.ts"), key("second.ts")]);
  expect(layout.tabs.filter((t) => !t.pinned)).toHaveLength(1);
  expect(layout.group).toBe(1);
  expect(layout.active[1]).toBe(layout.tabs[0]!.id);
  saveFileTabs(root, layout);
  expect(localStorage.getItem(name)).not.toContain("private");
  expect(localStorage.getItem(name)).not.toContain("other");
});
test("persist at most 64 tabs while keeping active editors and excluding other roots", () => {
  let layout = emptyTabs();
  for (let i = 0; i < 90; i++) layout = reduceTabs(layout, { type: "open", key: key("f" + i), pinned: true });
  layout = reduceTabs(layout, { type: "move", key: key("f0"), group: 1, index: 0 });
  saveFileTabs(root, layout);
  const restored = readFileTabs(root);
  expect(restored.tabs).toHaveLength(64);
  expect(restored.active).toEqual([keyId(key("f89")), keyId(key("f0"))]);
  expect(readFileTabs("project:other").tabs).toHaveLength(0);
});
test.each([false, true])(
  "a move replaces only the destination placeholder and never reuses its cursor (folder=%s)",
  (folder) => {
    const from = key(folder ? "src" : "src.md");
    const to = key(folder ? "dest" : "dest.md");
    const original = folder ? key("src/doc.md") : from;
    const dest = folder ? key("dest/doc.md") : to;
    const tabs = [
      { path: original.path, group: 0, pinned: true, active: true },
      { path: dest.path, group: 1, pinned: true, active: true },
      { path: "untouched.md", group: 1, pinned: true, active: false },
    ];
    localStorage.setItem(name, JSON.stringify({ at: 1, data: { tabs, group: 1 } }));
    off = bindSourceWorkspace();
    const s = useSource.getState();
    s.resume(root);
    recordPosition(original, { head: 4 });
    recordPosition(dest, { head: 90 });
    useSource.setState({
      locations: {
        [keyId(original)]: { line: 2, column: 1, request: 8 },
        [keyId(dest)]: { line: 7, column: 1, request: 6 },
      },
    });
    s.send({ type: "rename", from, to });
    const live = projectTabs(useSource.getState(), root);
    expect(live.tabs.map((t) => t.key)).toEqual([dest, key("untouched.md")]);
    expect(live.active).toEqual([keyId(original), keyId(key("untouched.md"))]);
    expect(live.group).toBe(0);
    expect(useSource.getState().locations).toEqual({ [keyId(dest)]: { line: 2, column: 1, request: 8 } });
    expect(readFileTabs(root).tabs[0]?.view?.head).toBe(4);
    s.send({ type: "rename", from: dest, to: key("next.md") });
    s.send({ type: "open", key: dest, pinned: true });
    expect(readFileTabs(root).tabs.find((t) => t.key.path === dest.path)?.view).toBeUndefined();
  },
);

test("opting back in resumes cursor-only saves on tabs that stayed open", () => {
  off = bindSourceWorkspace();
  const s = useSource.getState();
  s.send({ type: "open", key: key("stay.ts"), pinned: true });
  s.send({ type: "open", key: key("close.ts"), pinned: true });
  setWorkspaceEnabled(false);
  s.send({ type: "closed", key: key("close.ts") });
  recordPosition(key("stay.ts"), { head: 3 });
  window.dispatchEvent(new Event("pagehide"));
  expect(localStorage.getItem(name)).toBeNull();
  setWorkspaceEnabled(true);
  recordPosition(key("stay.ts"), { head: 4 });
  window.dispatchEvent(new Event("pagehide"));
  expect(readFileTabs(root).tabs.map((tab) => [tab.key.path, tab.view?.head])).toEqual([["stay.ts", 4]]);
});

test("a delayed cursor flush cannot recreate the file record before a remote removal reaches the project list", () => {
  off = bindSourceWorkspace();
  useSource.getState().send({ type: "open", key: key("owned.ts"), pinned: true });
  expect(localStorage.getItem(name)).not.toBeNull();
  recordPosition(key("owned.ts"), { head: 3 });
  localStorage.removeItem(name);
  window.dispatchEvent(new Event("pagehide"));
  expect(localStorage.getItem(name)).toBeNull();
});

test("a replaced preview forgets a pending link when the missing document has no lease to close", () => {
  off = bindSourceWorkspace();
  const s = useSource.getState();
  const gone = key("gone.md");
  s.send({ type: "open", key: gone });
  useSource.setState({ locations: { [keyId(gone)]: { line: 23, column: 1, request: 1 } } });
  s.send({ type: "open", key: key("other.md") });
  s.send({ type: "open", key: gone });
  expect(useSource.getState().locations).toEqual({});
});

test("a move before displaying the project updates a saved path without claiming the file", () => {
  saveFileTabs(root, reduceTabs(emptyTabs(), { type: "open", key: key("dir/saved.ts") }));
  off = bindSourceWorkspace();
  useSource.getState().send({ type: "rename", from: key("dir"), to: key("dest") });
  expect(readFileTabs(root).tabs[0]?.key.path).toBe("dest/saved.ts");
  expect(Object.keys(useDocuments.getState().docs)).toHaveLength(0);
});

test("a popout, disabled preference or existing open layout cannot replace the workspace", () => {
  const layout = reduceTabs(emptyTabs(), { type: "open", key: key("saved") });
  saveFileTabs(root, layout);
  const s = useSource.getState();
  s.resume(root);
  expect(useSource.getState().layouts.size).toBe(0);
  s.send({ type: "open", key: key("mine"), pinned: true });
  expect(readFileTabs(root).tabs[0]?.key.path).toBe("saved");
  off = bindSourceWorkspace();
  s.resume(root);
  expect(projectTabs(useSource.getState(), root).tabs.map((t) => t.key.path)).toEqual(["mine"]);
  setWorkspaceEnabled(false);
  s.send({ type: "open", key: key("new"), pinned: true });
  expect(localStorage.getItem(name)).toBeNull();
});

test("positions follow renames, never resurrect a closed tab, and flush on window close", () => {
  off = bindSourceWorkspace();
  const s = useSource.getState();
  s.send({ type: "open", key: key("a"), pinned: true });
  recordPosition(key("a"), { head: 10, top: 100, left: 2 });
  s.send({ type: "rename", from: key("a"), to: key("b") });
  expect(readFileTabs(root).tabs[0]?.view).toEqual({ head: 10, top: 100, left: 2 });
  s.send({ type: "open", key: key("a"), pinned: true });
  expect(readFileTabs(root).tabs[1]?.view).toBeUndefined();
  recordPosition(key("a"), { head: 3 });
  s.send({ type: "closed", key: key("a") });
  s.send({ type: "closed", key: key("b") });
  window.dispatchEvent(new Event("pagehide"));
  expect(localStorage.getItem(name)).toBeNull();
  s.send({ type: "open", key: key("a") });
  expect(readFileTabs(root).tabs[0]?.view).toBeUndefined();
  const sync = syncDocumentTabs();
  try {
    recordPosition(key("a"), { head: 9, top: 235 });
    useDocuments.setState({ windowClosing: true });
    expect(readFileTabs(root).tabs[0]?.view).toEqual({ head: 9, top: 235, left: 0 });
  } finally {
    sync();
  }
});

test("view metadata is numeric, finite and cannot carry extra fields", () => {
  const views = [
    { head: -1, top: 0, left: 0 },
    { head: 1, top: "4", left: 1 },
    { head: 3, top: 0, left: 1e12 },
    { head: 7, top: 3, left: 1, text: "private" },
  ];
  const tabs = views.map((view, i) => ({ path: String(i), group: 0, pinned: true, view }));
  localStorage.setItem(name, JSON.stringify({ at: 1, data: { tabs } }));
  const layout = readFileTabs(root);
  expect(layout.tabs.map((t) => t.view)).toEqual([undefined, undefined, undefined, { head: 7, top: 3, left: 1 }]);
  saveFileTabs(root, layout);
  expect(localStorage.getItem(name)).not.toContain("private");
});
