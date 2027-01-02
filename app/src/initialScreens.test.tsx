import { act, render, screen, waitFor } from "@testing-library/react";
import { expect, test, vi } from "vitest";
import { App } from "./App";
import { AgentDataProvider } from "./features/agents/AgentData";
import { ProjectDataProvider } from "./features/projects/ProjectData";
import { ProjectWire } from "./features/projects/test-wire";
import { ApiBackendProvider } from "./features/tools/api/backend";
import { FakeBackend } from "./features/tools/api/test-backend";
import { useToolsView } from "./features/tools/toolsView";
import { RpcProvider } from "./rpc/RpcProvider";
import { PAGES } from "./shell/pages";
import { KINDS } from "./workbench/kinds";

// Measure module evaluation, not just whether a screen happened to draw an element.
const { evaluated, screenModule } = vi.hoisted(() => {
  const evaluated: string[] = [];
  const screenModule = (name: string) => {
    evaluated.push(name);
    return { [name]: () => <p>{name}</p> };
  };
  return { evaluated, screenModule };
});
vi.mock("./features/terminal/TerminalView", () => screenModule("TerminalView"));
vi.mock(import("./features/agents/detail/AgentDetail"), async (load) => {
  evaluated.push("AgentDetail");
  return load();
});
vi.mock(import("./features/agents/records/Records"), async (load) => {
  evaluated.push("Records");
  return load();
});
vi.mock(import("./features/runs/CheckEvidence"), async (load) => {
  evaluated.push("CheckEvidence");
  return load();
});
vi.mock("./features/agents/chat/ChatTab", () => screenModule("ChatTab"));
vi.mock("./features/tools/api/ApiWorkspace", () => screenModule("ApiWorkspace"));
vi.mock("./features/tools/api/realtime/WsPanel", () => screenModule("WsPanel"));
vi.mock("./features/tools/api/importPlan", () => {
  evaluated.push("importPlan");
  return {};
});
vi.mock("./features/runs/RunsRoute", () => screenModule("RunsRoute"));
vi.mock("./features/runs/LogView", () => screenModule("LogView"));
vi.mock("./features/settings/SettingsPage", () => screenModule("SettingsPage"));
vi.mock("./features/source/editor/CodeEditor", () => screenModule("CodeEditor"));
vi.mock("./features/source/GitPane", () => screenModule("GitPane"));
vi.mock("./features/notes/NoteBody", () => screenModule("NoteBody"));
vi.mock("./features/notes/NotesList", () => screenModule("NotesList"));
vi.mock("./features/notes/RenameReport", () => screenModule("RenameReport"));
vi.mock("./ui/code/CodeView", () => screenModule("CodeView"));
vi.mock("./features/source/merge/MergeView", () => screenModule("MergeView"));
vi.mock(import("./features/documents/outsideText"), async (load) => {
  evaluated.push("outsideText");
  return load();
});
vi.mock(import("./features/documents/composition"), async (load) => {
  evaluated.push("watchComposition");
  return load();
});
vi.mock(import("./features/documents/EditorHost"), async (load) => {
  evaluated.push("EditorHost");
  return load();
});
vi.mock(import("./features/documents/editorText"), async (load) => {
  evaluated.push("editorText");
  return load();
});
vi.mock(import("@codemirror/state"), async (load) => {
  evaluated.push("@codemirror/state");
  return load();
});
vi.mock(import("./features/agents/chat/markdown/CodeBlock"), async (load) => {
  evaluated.push("CodeBlock");
  return load();
});
vi.mock(import("@codemirror/lang-markdown"), async (load) => {
  evaluated.push("Markdown");
  return load();
});

test("loading the application and its pane registry never evaluates inactive screens", async () => {
  expect(App).toBeTypeOf("function");
  const { component: Notes, validateSearch } = PAGES["/notes"]!;
  const link = { path: "폴더/기록.MD", rename: "ab12" };
  expect(validateSearch?.(link)).toEqual(link);
  expect(validateSearch?.({ path: "기록.txt", rename: "ab12!" })).toEqual({});
  expect(evaluated).toEqual([]);
  const page = KINDS.page!;
  const view = render(<>{page.render({ kind: "page", name: "settings" })}</>);
  await screen.findByText("SettingsPage");
  expect(evaluated).toEqual(["SettingsPage"]);
  useToolsView.getState().show({ view: "api", tool: "websocket" });
  view.rerender(
    <ApiBackendProvider backend={new FakeBackend()}>{page.render({ kind: "page", name: "tools" })}</ApiBackendProvider>,
  );
  await screen.findByText("WsPanel");
  expect(evaluated).toEqual(["SettingsPage", "WsPanel"]);
  act(() => useToolsView.getState().show({ view: "api" }));
  await screen.findByText("ApiWorkspace");
  expect(evaluated).toEqual(["SettingsPage", "WsPanel", "ApiWorkspace"]);
  act(() => useToolsView.getState().show({ view: "api", tool: "import" }));
  expect(screen.getByRole("dialog", { name: "가져오기" })).toBeVisible();
  await waitFor(() => expect(evaluated).toEqual(["SettingsPage", "WsPanel", "ApiWorkspace", "importPlan"]));
  view.rerender(<>{page.render({ kind: "page", name: "settings" })}</>);
  expect(screen.getByText("SettingsPage")).toBeVisible();
  const Runs = PAGES["/runs"]!.component;
  view.rerender(<Runs />);
  await screen.findByText("RunsRoute");
  expect(evaluated).toEqual(["SettingsPage", "WsPanel", "ApiWorkspace", "importPlan", "RunsRoute"]);
  const beforeNotes = evaluated.length;
  view.rerender(<Notes />);
  await screen.findByText("NotesList");
  expect(evaluated.slice(beforeNotes).sort()).toEqual(["NotesList", "RenameReport"]);

  // Switch tasks while the first detail import is pending. Only the current task may start a read.
  const wire = new ProjectWire();
  const pane = (id?: string) => (
    <RpcProvider client={wire.client}>
      <ProjectDataProvider>
        <AgentDataProvider>{id && KINDS.agent!.render({ kind: "agent", id })}</AgentDataProvider>
      </ProjectDataProvider>
    </RpcProvider>
  );
  view.rerender(pane());
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  expect(evaluated).not.toContain("AgentDetail");
  view.rerender(pane("previous"));
  expect(screen.getByText("에이전트 작업 상세 화면을 여는 중…")).toBeVisible();
  view.rerender(pane("current"));
  await waitFor(() => expect(wire.requests("agents.get")).toHaveLength(1));
  expect(wire.request("agents.get").params).toEqual({ id: "current" });
  expect(evaluated.filter((name) => name === "AgentDetail")).toHaveLength(1);
});
