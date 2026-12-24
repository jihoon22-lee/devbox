import { isolateHistory } from "@codemirror/commands";
import { EditorView } from "@codemirror/view";
import { createMemoryHistory, Outlet, RouterProvider } from "@tanstack/react-router";
import { act, render } from "@testing-library/react";
import { useEffect, useLayoutEffect } from "react";
import { vi } from "vitest";
import { RpcError } from "../../rpc/client";
import { RpcProvider, useRpcSession } from "../../rpc/RpcProvider";
import { buildRouter } from "../../shell/router";
import { SectionLayout } from "../../shell/SectionLayout";
import { ToastHost, TooltipProvider, useToasts } from "../../ui";
import { Area } from "../../workbench/Area";
import { followDocuments, resetAsked } from "../../workbench/documents";
import { watchInput } from "../../workbench/input";
import { activePane } from "../../workbench/layout";
import { resetWorkbench, startWorkbench, useWorkbench } from "../../workbench/store";
import { AgentDataProvider } from "../agents/AgentData";
import { DocumentCloseDialog } from "../documents/DocumentCloseDialog";
import { memoryJournal } from "../documents/offlineJournal";
import { NotesSession } from "../notes/session";
import { NotesWire } from "../notes/test-wire";
import { ProjectDataProvider } from "../projects/ProjectData";
import { useCurrentProject } from "../projects/store";
import { sourceSearch } from "./editor/location";
import { GitPane } from "./GitPane";
import { useSourceGit } from "./gitState";
import { useGitTools } from "./gitTools";
import { useMergeDrafts } from "./merge/model";
import { resetRenames } from "./positions";
import { SourceCommands } from "./SourceCommands";
import { SourceRoute } from "./SourceRoute";
import { SourceSession } from "./session";
import { useSource } from "./store";

/** CodeMirror measures text, which jsdom cannot. */
export function measureText() {
  Object.defineProperties(Range.prototype, {
    getClientRects: { configurable: true, value: () => [] },
    getBoundingClientRect: { configurable: true, value: () => new DOMRect() },
  });
}
/** What outlives a test: the stores, the layout and what is saved. */
export function resetSource() {
  localStorage.clear();
  resetWorkbench();
  resetAsked();
  resetRenames();
  useSource.setState({ recent: [], locations: {}, checks: {}, quickOpen: false });
  useGitTools.setState({ byProject: {} });
  useMergeDrafts.setState({ entries: {} });
  useSourceGit.setState({ entries: {}, confirmation: undefined });
  useToasts.setState({ items: [] });
  useCurrentProject.setState({ id: undefined, unlinked: false });
}
export const a = { root: "project:p", path: "a.ts" },
  b = { root: "project:p", path: "b.ts" };
export const expectState = {
  state: { branch: "main", headOid: "a", upstream: null, upstreamOid: null },
  indexHash: "i",
  worktreeHash: "w",
};
/** A `git.status` with these files changed and not staged. */
export const changed = (...files: { path: string; conflicted?: boolean }[]) => ({
  files: files.map(({ path, conflicted = false }) => ({
    path,
    indexStatus: conflicted ? "U" : ".",
    worktreeStatus: conflicted ? "U" : "M",
    oldPath: null,
    conflicted,
  })),
  warnings: [],
  expect: expectState,
});
export function sourceWire(textA = "alpha") {
  const wire = new NotesWire();
  wire.handlers["git.log"] = () => [];
  wire.handlers["git.blame"] = () => [];
  wire.handlers["git.diff"] = ({ path }) => ({
    path,
    oldPath: null,
    staged: false,
    patch: "",
    hunks: [],
    fileOnly: true,
    expect: { fingerprint: "f" },
  });
  wire.docs.write(a, textA);
  wire.docs.write(b, "beta");
  wire.handlers["files.stat"] = ({ key }) => {
    const file = key as typeof a;
    if (file.path === "gone.ts") throw new RpcError("files.not_found");
    return { key: file, kind: file.path === "link.ts" ? "symlink" : "file", readOnly: null, rev: { size: 5 } };
  };
  wire.docs.write({ root: "project:q", path: "q.ts" }, "other project");
  wire.handlers["projects.list"] = () => ({
    rev: "1",
    items: [
      { id: "p", name: "owned", path: "/owned/project", favorite: false, addedMs: 0 },
      { id: "q", name: "other", path: "/owned/q", favorite: false, addedMs: 0 },
    ],
  });
  wire.handlers["files.tree"] = (params) => ({
    entries: (params.projectId === "q" ? [{ root: "project:q", path: "q.ts" }] : [a, b]).map((key) => ({
      key,
      name: key.path,
      kind: "file",
    })),
    nextCursor: null,
  });
  return wire;
}
/** The pane of the active Git tools, else alpha's, drawn without the body: the screens alone. */
function Body() {
  const projectId = useWorkbench((state) => {
    const target = activePane(state.layout);
    return target?.kind === "source" ? target.projectId : "p";
  });
  return <GitPane key={projectId} projectId={projectId} />;
}
function Frame() {
  useEffect(() => watchInput(window), []);
  const { client } = useRpcSession();
  useLayoutEffect(() => followDocuments(client), [client]);
  return (
    <>
      <SectionLayout list={<Outlet />}>
        {/* The first screen lists the tasks. */}
        <AgentDataProvider>
          <Area />
        </AgentDataProvider>
      </SectionLayout>
      <ToastHost />
    </>
  );
}
export function show({
  restore = false,
  initial = "/source",
  textA = "alpha",
  area = false,
  imported = false,
}: {
  restore?: boolean;
  initial?: string;
  textA?: string;
  /** With the real body; else the pane stands beside the list on `/source`. */
  area?: boolean;
  /** Starts from what 1.0.5 left in the storage, as the first start after an update does. */
  imported?: boolean;
} = {}) {
  window.scrollTo = () => {};
  const wire = sourceWire(textA);
  useCurrentProject.setState({ id: "p" });
  if (imported) startWorkbench();
  const router = buildRouter(
    {
      frame: area ? Frame : () => <Outlet />,
      pages: {
        "/source": {
          component: area
            ? SourceRoute
            : () => (
                <>
                  <SourceRoute />
                  <Body />
                </>
              ),
          validateSearch: sourceSearch,
        },
      },
      settings: () => <p>설정</p>,
      popouts: [],
    },
    createMemoryHistory({ initialEntries: [initial] }),
  );
  const journal = memoryJournal();
  render(
    <RpcProvider client={wire.client}>
      <ProjectDataProvider>
        <NotesSession journal={journal} />
        <SourceSession restore={restore} />
        <SourceCommands />
        <DocumentCloseDialog />
        <TooltipProvider>
          <RouterProvider router={router} />
        </TooltipProvider>
      </ProjectDataProvider>
    </RpcProvider>,
  );
  return { wire, router, journal };
}
export function type(input: HTMLElement, text: string) {
  const view = EditorView.findFromDOM(input)!;
  act(() =>
    view.dispatch({ changes: { from: view.state.doc.length, insert: text }, annotations: isolateHistory.of("full") }),
  );
}
/** Holds the replies of one method until the returned function runs. */
export function hold(docs: ReturnType<typeof show>["wire"]["docs"], held: string) {
  let resume!: () => void;
  const gate = new Promise<void>((resolve) => {
    resume = resolve;
  });
  const call = docs.call.bind(docs);
  vi.spyOn(docs, "call").mockImplementation(async (method, params) => {
    if (method === held) await gate;
    return call(method, params);
  });
  return resume;
}
interface Old {
  path: string;
  group?: number;
  active?: boolean;
  view?: { head: number; top: number; left: number };
}
/** The record of 1.0.5 of project p, with the source section as the one it last showed. */
export function old(tabs: Old[], group = 0) {
  const rows = tabs.map(({ path, group = 0, active = false, view }) => ({ path, group, active, pinned: true, view }));
  localStorage.setItem("devbox.workspace.v1.files.p", JSON.stringify({ at: 10, data: { tabs: rows, group } }));
  localStorage.setItem("devbox.lastSection", "/source");
}
