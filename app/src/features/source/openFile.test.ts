import { afterEach, beforeEach, expect, test } from "vitest";
import { useToasts } from "../../ui";
import { followDocuments } from "../../workbench/documents";
import { activePane, targetsIn } from "../../workbench/layout";
import { openTarget } from "../../workbench/open";
import { resetWorkbench, useWorkbench } from "../../workbench/store";
import { memoryJournal } from "../documents/offlineJournal";
import { useDocuments } from "../documents/store";
import { FakeDocumentsDaemon } from "../documents/test-daemon";
import { NotesWire } from "../notes/test-wire";
import { openFile } from "./openFile";
import { useSource } from "./store";

const a = { root: "project:p", path: "a.ts" };
let stop: () => void, off: () => void;
const panes = () => useWorkbench.getState().layout.tabs.flatMap((tab) => targetsIn(tab.root));
beforeEach(() => {
  resetWorkbench();
  localStorage.clear();
  useToasts.setState({ items: [] });
  useSource.setState({ recent: [], locations: {}, checks: {} });
  const daemon = new FakeDocumentsDaemon();
  daemon.write(a, "A");
  stop = useDocuments.getState().connect(daemon, { journal: memoryJournal() });
  off = followDocuments(new NotesWire().client);
});
afterEach(() => {
  off();
  stop();
  resetWorkbench();
});

test("opening a richer record keeps only a document key in the layout, the request and the recent files", () => {
  const hit = { ...a, title: null, line: null, snippet: a.path, rangesUtf16: [] };
  expect(openFile(hit, { location: { line: 3, column: 2 } })).toBe(true);
  expect(panes()).toStrictEqual([{ kind: "document", ...a }]);
  expect(activePane(useWorkbench.getState().layout)).toStrictEqual({ kind: "document", ...a });
  expect(useSource.getState().recent).toStrictEqual([a]);
  expect(JSON.parse(localStorage.getItem("devbox.source.recent")!)).toStrictEqual([a]);
  expect(Object.values(useSource.getState().locations)).toMatchObject([{ line: 3, column: 2 }]);
});

test("a wrong path or no free tab changes nothing and says false", () => {
  expect(openFile({ root: "project:p", path: "../a" }, { location: { line: 1, column: 1 } })).toBe(false);
  expect(openFile({ root: "vault", path: "a.md" })).toBe(false);
  for (let i = 0; i < 64; i++) openTarget({ kind: "terminal", id: `${i}` });
  expect(openFile(a, { location: { line: 1, column: 1 } })).toBe(false);
  expect(useSource.getState().locations).toEqual({});
  expect(useSource.getState().recent).toEqual([]);
});

test("a window that is closing opens nothing", () => {
  useDocuments.setState({ windowClosing: true });
  expect(openFile(a)).toBe(false);
  expect(panes()).toEqual([]);
  useDocuments.setState({ windowClosing: false });
});
