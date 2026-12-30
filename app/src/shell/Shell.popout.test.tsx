import { EditorView } from "@codemirror/view";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { useStartDraft } from "../features/agents/start/startDraft";
import { profiles, task } from "../features/agents/test-fixtures";
import { DocumentCloseDialog } from "../features/documents/DocumentCloseDialog";
import { keyId } from "../features/documents/offlineJournal";
import { useDocuments } from "../features/documents/store";
import { NotesWire } from "../features/notes/test-wire";
import { useCurrentProject } from "../features/projects/store";
import { projects } from "../features/projects/test-wire";
import { trustPreview } from "../features/projects/trust-fixtures";
import { openSettings } from "../features/settings/open";
import { useApiTabs } from "../features/tools/api/store";
import { sendToTransforms, useTransformHandoff } from "../features/tools/transforms/handoff";
import { RpcProvider } from "../rpc/RpcProvider";
import { TooltipProvider, useToasts } from "../ui";
import { resetWorkbench } from "../workbench/store";
import { useCommands } from "./commands";
import { NativeQuitPreparation } from "./NativeQuitPreparation";
import { Shell } from "./Shell";
// Load the real editor module before timing popout readiness and the native close handler.
import "../features/notes/NoteBody";

const native = vi.hoisted(() => ({
  label: "",
  invoke: vi.fn(async (command: string) => (command === "quit_window_ready" ? 42 : undefined)),
  close: undefined as undefined | ((event: { preventDefault(): void }) => Promise<void>),
  destroy: vi.fn(async () => {}),
  emitTo: vi.fn(async () => {}),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: native.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}), emitTo: native.emitTo }));
vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({
    label: native.label,
    destroy: native.destroy,
    onFocusChanged: async () => () => {},
    onCloseRequested: async (close: typeof native.close) => {
      native.close = close;
      return () => {
        native.close = undefined;
      };
    },
  }),
}));
vi.mock("../features/documents/offlineJournal", async (original) => {
  const journal = await original<typeof import("../features/documents/offlineJournal")>();
  return { ...journal, indexedDbJournal: journal.memoryJournal };
});
vi.mock("../features/terminal/TerminalView", () => ({ TerminalView: () => <div /> }));

beforeAll(() => {
  Object.defineProperties(Range.prototype, {
    getClientRects: { configurable: true, value: () => [] },
    getBoundingClientRect: { configurable: true, value: () => new DOMRect() },
  });
});
beforeEach(() => {
  resetWorkbench();
  localStorage.clear();
});
beforeEach(() => {
  vi.stubGlobal("__TAURI_INTERNALS__", {});
  vi.spyOn(window, "scrollTo").mockImplementation(() => {});
  useCurrentProject.getState().set("a");
});
afterEach(() => {
  cleanup();
  useToasts.setState({ items: [] });
  useApiTabs.getState().reset();
  useStartDraft.getState().clear();
  useCurrentProject.getState().set(undefined);
  vi.unstubAllGlobals();
  vi.clearAllMocks();
  window.history.replaceState({}, "", "/");
});
const code = { root: "project:a", path: "a.ts" };
const note = { root: "vault", path: "a.md" };
const codePath = `/popout/code/${encodeURIComponent(keyId(code))}`;
function mount(kind: string, path: string) {
  native.label = `popout-${kind}-owned`;
  window.history.replaceState({}, "", path);
  const wire = new NotesWire();
  wire.handlers["projects.list"] = () => ({ rev: "1", items: projects });
  wire.handlers["agents.list"] = () => ({ rev: "1", items: [task("a1", "waiting")] });
  wire.handlers["agents.profiles"] = () => ({ items: profiles });
  wire.docs.write(code, "alpha");
  wire.docs.write(note, "alpha");
  render(
    <RpcProvider client={wire.client}>
      <TooltipProvider>
        {"__TAURI_INTERNALS__" in window && <NativeQuitPreparation />}
        <DocumentCloseDialog />
        <Shell />
      </TooltipProvider>
    </RpcProvider>,
  );
  return wire;
}

test.each([
  { kind: "code", label: "코드 편집기", key: code, path: codePath },
  { kind: "note", label: "노트 편집기", key: note, path: "/popout/note/a.md" },
])("section shortcuts keep the $kind buffer and native X handler live", async ({ kind, label, key, path }) => {
  const wire = mount(kind, path);
  const input = await screen.findByRole("textbox", { name: label });
  await waitFor(() => expect(input).toHaveTextContent("alpha"));
  await waitFor(() => expect(native.close).toBeTypeOf("function"));
  const editor = EditorView.findFromDOM(input)!;
  const originalUrl = window.location.href;
  act(() => editor.dispatch({ changes: { from: 5, insert: " draft" } }));
  const close = native.close!;
  await act(async () => {
    fireEvent.keyDown(input, { code: "Digit6", ctrlKey: true });
  });
  expect(native.close).toBe(close);
  expect(native.invoke.mock.calls.filter(([name]) => name === "quit_window_ready")).toHaveLength(1);
  expect(native.invoke.mock.calls.some(([name]) => name === "quit_window_not_ready")).toBe(false);
  expect(window.location.href).toBe(originalUrl);
  expect(input).toBeInTheDocument();
  expect(useDocuments.getState().find(key)?.text).toBe("alpha draft");
  expect(native.emitTo).toHaveBeenCalledWith("main", "devbox://open-main", "go./tools");
  const preventDefault = vi.fn();
  let request!: Promise<void>;
  act(() => {
    request = native.close!({ preventDefault });
  });
  if (kind === "code") {
    await screen.findByRole("dialog", { name: "저장하지 않은 파일" });
    expect(native.destroy).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "취소" }));
  }
  await act(async () => request);
  expect(preventDefault).toHaveBeenCalled();
  if (kind === "code") {
    expect(native.destroy).not.toHaveBeenCalled();
    expect(useDocuments.getState().find(key)?.text).toBe("alpha draft");
  } else {
    expect(wire.docs.count("documents.save")).toBe(1);
    expect(native.destroy).toHaveBeenCalledOnce();
  }
});

test("the agent popout has no local API creation command or tools workspace", async () => {
  mount("agent", "/popout/agent/a1");
  await screen.findByRole("article", { name: "에이전트 작업 상세" });
  await act(async () => useCommands.getState().items.get("tools.api.new")?.run());
  expect(useApiTabs.getState().tabs).toHaveLength(0);
  expect(window.location.pathname).toBe("/popout/agent/a1");
  expect(screen.queryByRole("navigation", { name: "섹션" })).toBeNull();
});

test("popout shortcuts ask only the main window to open its sections, dialogs and palette", async () => {
  mount("agent", "/popout/agent/a1");
  await screen.findByRole("article", { name: "에이전트 작업 상세" });
  for (const [code, ctrlKey, shiftKey, expected] of [
    ["Digit1", true, false, "go./agents"],
    ["Digit2", true, false, "go./terminal"],
    ["Digit3", true, false, "go./runs"],
    ["Digit4", true, false, "go./source"],
    ["Digit5", true, false, "go./notes"],
    ["Digit6", true, false, "go./tools"],
    ["KeyJ", true, true, "agents.nextWaiting"],
    // The popout shows an agent, so its work folder travels with the request.
    ["KeyN", true, true, { newAgent: { kind: "folder", path: "/fixture/worktree" } }],
    ["KeyP", true, false, "source.quickOpen"],
    ["KeyO", true, true, "projects.open"],
    ["KeyP", true, true, "palette"],
    ["KeyK", true, false, "palette"],
    ["F1", false, false, "palette"],
  ] as const) {
    native.emitTo.mockClear();
    await act(async () => {
      fireEvent.keyDown(window, { code, ctrlKey, shiftKey });
    });
    expect(native.emitTo).toHaveBeenCalledExactlyOnceWith("main", "devbox://open-main", expected);
    expect(window.location.pathname).toBe("/popout/agent/a1");
    expect(screen.queryByRole("dialog")).toBeNull();
  }
  act(() => openSettings("agents"));
  expect(native.emitTo).toHaveBeenLastCalledWith("main", "devbox://open-main", "settings.tab.agents");
  expect(window.location.pathname).toBe("/popout/agent/a1");
});

test("the note popout can still follow a backlink, go back, go forward and track renames", async () => {
  const wire = mount("note", "/popout/note/a.md");
  const next = { root: "vault", path: "b.md" };
  const moved = { root: "vault", path: "nested/next.md" };
  wire.docs.write(next, "beta");
  wire.handlers["notes.backlinks"] = () => ({
    rev: "1",
    items: [{ title: "다음 노트", src: "b.md", line: 1, fromUtf16: 0 }],
  });
  const input = await screen.findByRole("textbox", { name: "노트 편집기" });
  await waitFor(() => expect(input).toHaveTextContent("alpha"));
  const close = native.close;
  fireEvent.click(screen.getByRole("button", { name: "백링크" }));
  fireEvent.click(await screen.findByRole("button", { name: /다음 노트/ }));
  await waitFor(() => expect(input).toHaveTextContent("beta"));
  fireEvent.keyDown(window, { code: "ArrowLeft", altKey: true });
  await waitFor(() => expect(input).toHaveTextContent("alpha"));
  fireEvent.mouseUp(window, { button: 4 });
  await waitFor(() => expect(input).toHaveTextContent("beta"));
  wire.docs.move(next, moved);
  act(() => wire.emit("documents.moved", { from: next, to: moved }));
  await waitFor(() => expect(decodeURIComponent(window.location.pathname)).toBe("/popout/note/nested/next.md"));
  expect(native.close).toBe(close);
  expect(wire.docs.count("documents.claim")).toBe(2);
  expect(native.emitTo).not.toHaveBeenCalled();
});

test("an agent window cannot acquire a note editor by opening a mismatched popout URL", async () => {
  const wire = mount("agent", "/popout/note/a.md");
  await waitFor(() => expect(wire.requests("agents.list")).toHaveLength(1));
  await act(async () => {
    await useDocuments.getState().settled();
  });
  expect(screen.queryByRole("textbox", { name: "노트 편집기" })).toBeNull();
  expect(wire.docs.count("documents.claim")).toBe(0);
});

test("creating an agent from the note waits for start, then passes only its finished id to main", async () => {
  const wire = mount("note", "/popout/note/a.md");
  wire.handlers["projects.trust_preview"] = () => trustPreview("a", { requiresApproval: false });
  wire.handlers["projects.prompts"] = () => ({ items: [] });
  wire.handlers["agents.start"] = () => task("created", "preparing");
  const input = await screen.findByRole("textbox", { name: "노트 편집기" });
  await waitFor(() => expect(input).toHaveTextContent("alpha"));
  fireEvent.click(screen.getByRole("button", { name: "에이전트 작업 만들기" }));
  expect(await screen.findByLabelText("지시문")).toHaveValue("alpha");
  fireEvent.change(screen.getByLabelText("제목"), { target: { value: "New task" } });
  expect(wire.requests("agents.start")).toHaveLength(0);
  expect(native.emitTo).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "시작" }));
  await waitFor(() =>
    expect(native.emitTo).toHaveBeenCalledExactlyOnceWith("main", "devbox://open-main", { agent: "created" }),
  );
  expect(wire.requests("agents.start")).toHaveLength(1);
  expect(window.location.pathname).toBe("/popout/note/a.md");
  expect(input).toBeInTheDocument();
});

test("a selected transform input leaves no pending text, tools URL or local API tab in the popout", async () => {
  mount("terminal", "/popout/terminal/term");
  await waitFor(() => expect(useCommands.getState().items.has("go./tools")).toBe(true));
  await act(async () => sendToTransforms('{"a":1}', "terminal"));
  expect(native.emitTo).toHaveBeenCalledExactlyOnceWith("main", "devbox://open-main", {
    source: "terminal",
    text: '{"a":1}',
  });
  expect(useTransformHandoff.getState().pending).toBeNull();
  expect(window.location.pathname).toBe("/popout/terminal/term");
  expect(useApiTabs.getState().tabs).toHaveLength(0);
});

test("an unavailable main window does not turn the browser popout into the main window", async () => {
  vi.unstubAllGlobals();
  mount("agent", "/popout/agent/a1");
  await screen.findByRole("article", { name: "에이전트 작업 상세" });
  await act(async () => {
    fireEvent.keyDown(window, { code: "KeyJ", ctrlKey: true, shiftKey: true });
  });
  expect(window.location.pathname).toBe("/popout/agent/a1");
  expect(useToasts.getState().items.at(-1)?.title).toContain("주 창");
});

test("a terminal popout asks the main window for a new terminal in its shell's folder", async () => {
  mount("terminal", "/popout/terminal/term");
  await waitFor(() => expect(useCommands.getState().items.has("go./tools")).toBe(true));
  await act(async () => {
    fireEvent.keyDown(window, { code: "KeyT", ctrlKey: true, shiftKey: true });
  });
  expect(native.emitTo).toHaveBeenCalledExactlyOnceWith("main", "devbox://open-main", {
    newTerminal: { kind: "terminal", id: "term" },
  });
});

test("the capture window has no new terminal shortcut", async () => {
  vi.spyOn(document, "hasFocus").mockReturnValue(true);
  mount("capture", "/popout/capture");
  await waitFor(() => expect(useCommands.getState().items.has("go./tools")).toBe(true));
  const input = await screen.findByRole("textbox", { name: "캡처할 내용" });
  await waitFor(() => expect(input).toHaveFocus());
  await act(async () => {
    fireEvent.keyDown(input, { code: "KeyT", ctrlKey: true, shiftKey: true });
    fireEvent.keyDown(window, { code: "KeyT", ctrlKey: true, shiftKey: true });
  });
  expect(native.emitTo).not.toHaveBeenCalled();
});
