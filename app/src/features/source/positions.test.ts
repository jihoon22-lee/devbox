import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { openPane } from "../../workbench/layout";
import { changeLayout, resetWorkbench } from "../../workbench/store";
import { documentTarget } from "../../workbench/target";
import { keyId } from "../documents/offlineJournal";
import { useDocuments } from "../documents/store";
import { setWorkspaceEnabled, useWorkspace } from "../projects/workspace";
import {
  bindPositions,
  forgetPosition,
  movePaths,
  recordPosition,
  rememberPosition,
  resetRenames,
  savedPosition,
} from "./positions";
import { useSource } from "./store";

const root = "project:p";
const key = (path: string) => ({ root, path });
const name = "devbox.workspace.v1.views.p";
const old = "devbox.workspace.v1.files.p";
let off: (() => void) | undefined;
const stored = () => JSON.parse(localStorage.getItem(name)!).data.files as { path: string; head: number }[];
const flush = () => window.dispatchEvent(new Event("pagehide"));
const oldRecord = (tabs: object[]) => localStorage.setItem(old, JSON.stringify({ at: 1, data: { group: 0, tabs } }));
/** A drawn file pane, then what the editor reports. */
function move(path: string, head: number, top = 0) {
  rememberPosition(key(path));
  recordPosition(key(path), { head, top });
  flush();
}

beforeEach(() => {
  resetRenames();
  resetWorkbench();
  localStorage.clear();
  useSource.setState({ recent: [], locations: {}, checks: {} });
  setWorkspaceEnabled(true);
});
afterEach(() => {
  off?.();
  off = undefined;
  useDocuments.setState({ windowClosing: false });
});

test("nothing is read or written where the positions are not bound, as in a popout", () => {
  rememberPosition(key("a"));
  recordPosition(key("a"), { head: 3 });
  flush();
  expect(savedPosition(key("a"), "1")).toBeUndefined();
  expect(localStorage.getItem(name)).toBeNull();
});

test("a drawn pane makes the record, and later moves are written together after 300 ms", () => {
  vi.useFakeTimers();
  off = bindPositions();
  rememberPosition(key("a"));
  expect(stored()).toEqual([{ path: "a", head: 0, top: 0, left: 0 }]);
  const writes = vi.spyOn(Storage.prototype, "setItem");
  for (let head = 1; head <= 5; head++) recordPosition(key("a"), { head });
  vi.advanceTimersByTime(299);
  expect(writes).not.toHaveBeenCalled();
  vi.advanceTimersByTime(1);
  expect(writes).toHaveBeenCalledTimes(1);
  expect(stored()[0]!.head).toBe(5);
  vi.useRealTimers();
});

test("the positions of 1.0.5 are read once and its record stays as it was", () => {
  oldRecord([
    { path: "a", group: 0, pinned: true, active: true, view: { head: 4, top: 90, left: 27 } },
    { path: "b", group: 1, pinned: true, active: true, view: { head: 2, top: 0, left: 0 } },
  ]);
  const before = localStorage.getItem(old);
  off = bindPositions();
  expect(savedPosition(key("a"), "1")).toEqual({ value: { head: 4, top: 90, left: 27 }, initial: true });
  expect(savedPosition(key("a"), "1")!.initial).toBe(false);
  rememberPosition(key("a"));
  expect(stored()).toEqual([
    { path: "a", head: 4, top: 90, left: 27 },
    { path: "b", head: 2, top: 0, left: 0 },
  ]);
  forgetPosition(key("b"));
  expect(savedPosition(key("b"), "1")!.value).toBeUndefined();
  expect(localStorage.getItem(old)).toBe(before);
});

test("the 65th file pushes the oldest one out", () => {
  off = bindPositions();
  for (let i = 0; i < 65; i++) move(`f${i}`, i);
  expect(stored()).toHaveLength(64);
  expect(stored()[0]!.path).toBe("f64");
  expect(stored().map((row) => row.path)).not.toContain("f0");
});

test("long paths drop the oldest before the record is too large", () => {
  off = bindPositions();
  const long = (i: number) => `${String(i).padStart(3, "0")}/${"x".repeat(1500)}`;
  for (let i = 0; i < 40; i++) move(long(i), i);
  expect(localStorage.getItem(name)!.length).toBeLessThanOrEqual(32_100);
  expect(stored()[0]!.path).toBe(long(39));
  expect(stored()[0]!.head).toBe(39);
  expect(stored().length).toBeLessThan(40);
  expect(useWorkspace.getState().unavailable).toBe(false);
});

test("paths that are not relative project paths are never written", () => {
  off = bindPositions();
  for (const path of ["../a", String.raw`C:\a`, "/abs", ".git/config"]) move(path, 1);
  expect(localStorage.getItem(name)).toBeNull();
});

test("turning the preference off removes every record, and on writes the open files again", () => {
  off = bindPositions();
  changeLayout((now) => openPane(now, documentTarget(key("stay.ts")), { place: "tab", show: true }));
  move("stay.ts", 3);
  move("closed.ts", 1);
  oldRecord([]);
  localStorage.setItem("devbox.workspace.v1.run.p", "{}");
  setWorkspaceEnabled(false);
  expect(Object.keys(localStorage).filter((k) => k.startsWith("devbox.workspace.v1."))).toEqual([]);
  recordPosition(key("stay.ts"), { head: 4 });
  flush();
  expect(localStorage.getItem(name)).toBeNull();
  setWorkspaceEnabled(true);
  expect(stored()).toEqual([{ path: "stay.ts", head: 4, top: 0, left: 0 }]);
});

test("a delayed write cannot recreate a record that another window removed", () => {
  off = bindPositions();
  rememberPosition(key("owned.ts"));
  recordPosition(key("owned.ts"), { head: 3 });
  localStorage.removeItem(name);
  flush();
  expect(localStorage.getItem(name)).toBeNull();
});

test("a window that begins to close writes at once and takes nothing more", () => {
  off = bindPositions();
  rememberPosition(key("a"));
  recordPosition(key("a"), { head: 9, top: 235 });
  useDocuments.setState({ windowClosing: true });
  expect(stored()[0]).toEqual({ path: "a", head: 9, top: 235, left: 0 });
  recordPosition(key("a"), { head: 1 });
  flush();
  expect(stored()[0]!.head).toBe(9);
});

test.each([false, true])(
  "a move takes the position, the recent file and the waiting line with it (folder=%s)",
  (folder) => {
    const from = key(folder ? "src" : "src.md");
    const to = key(folder ? "dest" : "dest.md");
    const original = folder ? key("src/doc.md") : from;
    const dest = folder ? key("dest/doc.md") : to;
    off = bindPositions();
    move(original.path, 4);
    move(dest.path, 90);
    useSource.setState({
      recent: [dest, original],
      locations: {
        [keyId(original)]: { line: 2, column: 1, request: 8 },
        [keyId(dest)]: { line: 7, column: 1, request: 6 },
      },
    });
    movePaths(from, to);
    // The daemon's topic and the store's new key both report one rename.
    movePaths(from, to);
    expect(stored()).toEqual([{ path: dest.path, head: 4, top: 0, left: 0 }]);
    expect(savedPosition(dest, "1")!.value?.head).toBe(4);
    expect(savedPosition(original, "1")!.value).toBeUndefined();
    expect(useSource.getState().recent).toEqual([dest]);
    expect(useSource.getState().locations).toEqual({ [keyId(dest)]: { line: 2, column: 1, request: 8 } });
  },
);

test("a move moves a saved path of a project that was not drawn, the old record staying", () => {
  oldRecord([{ path: "dir/saved.ts", group: 0, pinned: true, active: true, view: { head: 6, top: 0, left: 0 } }]);
  const before = localStorage.getItem(old);
  off = bindPositions();
  movePaths(key("dir"), key("dest"));
  expect(stored().map((row) => row.path)).toEqual(["dest/saved.ts"]);
  expect(localStorage.getItem(old)).toBe(before);
  expect(Object.keys(useDocuments.getState().docs)).toHaveLength(0);
});

test("forgetting a file drops its waiting line too", () => {
  off = bindPositions();
  useSource.setState({ locations: { [keyId(key("gone.md"))]: { line: 23, column: 1, request: 1 } } });
  forgetPosition(key("gone.md"));
  expect(useSource.getState().locations).toEqual({});
});

test("stored numbers are checked", () => {
  const files = [
    { path: "a", head: -1, top: 0, left: 0 },
    { path: "b", head: 7, top: 3, left: 1, text: "private" },
  ];
  localStorage.setItem(name, JSON.stringify({ at: 1, data: { files } }));
  off = bindPositions();
  expect(savedPosition(key("a"), "1")!.value).toBeUndefined();
  expect(savedPosition(key("b"), "1")!.value).toEqual({ head: 7, top: 3, left: 1 });
  rememberPosition(key("b"));
  expect(localStorage.getItem(name)).not.toContain("private");
});

test("a renamed file does not take the cursor or the line that waited under its new name", () => {
  off = bindPositions();
  move("b.ts", 90);
  useSource.setState({
    locations: { [keyId(key("b.ts"))]: { line: 7, column: 1, request: 6 } },
    recent: [key("b.ts"), key("c.ts")],
  });
  // Nothing is known of a.ts. The rename is reported three times.
  for (let i = 0; i < 3; i++) movePaths(key("a.ts"), key("b.ts"));
  expect(savedPosition(key("b.ts"), "1")!.value).toBeUndefined();
  expect(useSource.getState().locations).toEqual({});
  expect(useSource.getState().recent).toEqual([key("c.ts")]);
  expect(stored()).toEqual([]);
});

test("the later reports of a rename leave what the first one moved, and a new rename is applied again", () => {
  off = bindPositions();
  move("a.ts", 4);
  move("b.ts", 90);
  for (let i = 0; i < 3; i++) movePaths(key("a.ts"), key("b.ts"));
  expect(savedPosition(key("b.ts"), "1")!.value?.head).toBe(4);
  // b.ts goes, a new a.ts is shown, then another b.ts is left behind and a.ts takes its name again.
  forgetPosition(key("b.ts"));
  move("a.ts", 2);
  move("b.ts", 50);
  movePaths(key("a.ts"), key("b.ts"));
  expect(savedPosition(key("b.ts"), "2")!.value?.head).toBe(2);
});

test("a rename made again after the way back is applied again", () => {
  off = bindPositions();
  const to = (from: string, next: string) => {
    for (let i = 0; i < 3; i++) movePaths(key(from), key(next));
  };
  move("a.ts", 4);
  to("a.ts", "b.ts");
  to("b.ts", "a.ts");
  useSource.setState({ locations: { [keyId(key("b.ts"))]: { line: 7, column: 1, request: 6 } } });
  to("a.ts", "b.ts");
  expect(savedPosition(key("b.ts"), "1")!.value?.head).toBe(4);
  expect(savedPosition(key("a.ts"), "1")!.value).toBeUndefined();
  expect(useSource.getState().locations).toEqual({});
});

test.each(["file first", "folder first"])(
  "a folder renamed with an open file in it keeps what each of its files had, reported %s",
  (order) => {
    off = bindPositions();
    move("src/open.ts", 4);
    move("src/closed.ts", 9);
    const line = { line: 2, column: 1, request: 8 };
    useSource.setState({
      recent: [key("src/open.ts"), key("src/closed.ts")],
      locations: { [keyId(key("src/open.ts"))]: line },
    });
    // The open document reports its own path, the folder is reported by the two event listeners.
    const file = () => movePaths(key("src/open.ts"), key("dest/open.ts"));
    const folder = () => movePaths(key("src"), key("dest"));
    for (const report of order === "file first" ? [file, folder, folder] : [folder, file, folder]) report();
    flush();
    expect(savedPosition(key("dest/open.ts"), "1")!.value?.head).toBe(4);
    expect(savedPosition(key("dest/closed.ts"), "1")!.value?.head).toBe(9);
    expect(useSource.getState().recent).toEqual([key("dest/open.ts"), key("dest/closed.ts")]);
    expect(useSource.getState().locations).toEqual({ [keyId(key("dest/open.ts"))]: line });
  },
);
