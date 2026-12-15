import { afterEach, beforeEach, expect, test } from "vitest";
import { keyId } from "../../documents/offlineJournal";
import { useDocuments } from "../../documents/store";
import { setWorkspaceEnabled } from "../../projects/workspace";
import { bindSourceWorkspace, projectTabs, useSource } from "../store";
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
