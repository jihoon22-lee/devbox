import { afterEach, beforeEach, expect, test } from "vitest";
import { memoryJournal } from "../documents/offlineJournal";
import { useDocuments } from "../documents/store";
import { FakeDocumentsDaemon } from "../documents/test-daemon";
import { projectTabs, syncDocumentTabs, useSource } from "./store";

const a = { root: "project:p", path: "a.ts" },
  b = { root: "project:p", path: "b.ts" };
const other = { root: "project:q", path: "a.ts" };
let stop: () => void, off: () => void;
beforeEach(() => {
  const daemon = new FakeDocumentsDaemon();
  daemon.write(a, "A");
  daemon.write(b, "B");
  daemon.write(other, "different project");
  stop = useDocuments.getState().connect(daemon, { journal: memoryJournal() });
  useSource.setState({ layouts: new Map(), recent: [], locations: {} });
  off = syncDocumentTabs();
});
afterEach(() => {
  off();
  stop();
});
test("another project's preview never closes the first project's document", async () => {
  const source = useSource.getState();
  await source.open(a);
  await useDocuments.getState().settled();
  await source.open(other);
  await useDocuments.getState().settled();
  expect(useDocuments.getState().find(a)?.text).toBe("A");
  expect(useDocuments.getState().find(other)?.text).toBe("different project");
  await source.open(b);
  await useDocuments.getState().settled();
  expect(useDocuments.getState().find(a)).toBeUndefined();
  expect(useDocuments.getState().find(other)?.text).toBe("different project");
});
test("opening a richer record keeps only a document key in requests, tabs and recent storage", async () => {
  const hit = { ...a, title: null, line: null, snippet: a.path, rangesUtf16: [] };
  await useSource.getState().open(hit);
  await useDocuments.getState().settled();
  expect(useDocuments.getState().find(a)?.key).toStrictEqual(a);
  expect(projectTabs(useSource.getState(), a.root).tabs[0]?.key).toStrictEqual(a);
  expect(useSource.getState().recent).toStrictEqual([a]);
  expect(JSON.parse(localStorage.getItem("devbox.source.recent")!)).toStrictEqual([a]);
});
test("the active split and preview target belong to the selected project", async () => {
  const source = useSource.getState();
  await source.open(a, { pinned: true });
  source.send({ type: "move", key: a, group: 1, index: 0 });
  await source.open(other);
  expect(projectTabs(useSource.getState(), other.root).tabs.find((t) => t.key.root === other.root)?.group).toBe(0);
  await source.open(b);
  expect(projectTabs(useSource.getState(), a.root).tabs.find((t) => t.key.path === b.path)?.group).toBe(1);
});
test("dirty previews pin synchronously and opening another file preserves their buffer", async () => {
  await useSource.getState().open(a);
  await useDocuments.getState().settled();
  useDocuments.getState().edit(a, "draft");
  await useSource.getState().open(b);
  expect(projectTabs(useSource.getState(), a.root).tabs).toHaveLength(2);
  expect(projectTabs(useSource.getState(), a.root).tabs.find((t) => t.key.path === "a.ts")?.pinned).toBe(true);
  expect(useDocuments.getState().find(a)?.text).toBe("draft");
});
test("a durable close removes a tab but a missing choice does not discard it", async () => {
  await useSource.getState().open(a);
  await useDocuments.getState().settled();
  useDocuments.getState().edit(a, "draft");
  expect(await useSource.getState().close(a)).toBe(false);
  expect(projectTabs(useSource.getState(), a.root).tabs).toHaveLength(1);
  expect(await useSource.getState().close(a, "keep")).toBe(true);
  expect(projectTabs(useSource.getState(), a.root).tabs).toHaveLength(0);
});
