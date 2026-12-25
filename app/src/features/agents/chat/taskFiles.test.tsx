import { EditorView } from "@codemirror/view";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { TimelineItem } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { TooltipProvider, useToasts } from "../../../ui";
import { PaneContext } from "../../../workbench/pane";
import { file, page, view } from "../../folders/test-wire";
import { ProjectDataProvider } from "../../projects/ProjectData";
import { openFile } from "../../source/openFile";
import { AgentDataProvider } from "../AgentData";
import { AgentDetail } from "../detail/AgentDetail";
import { useAgentsData } from "../hooks";
import type { AgentTask } from "../model";
import { chatTask, conversation } from "../test-fixtures";
import { AutoWire } from "../test-panes";
import { useAgentsUi } from "../ui";
import { openedOf } from "./opened";
import { inside } from "./taskFiles";
import { row, sizedList } from "./testing";

vi.mock("../../source/openFile", () => ({ openFile: vi.fn(() => true) }));
vi.mock("../../terminal/TerminalView", () => ({ TerminalView: () => null }));

test.each([
  ["/w/app/src/a.ts", "src/a.ts"],
  ["./src/../b.ts", "b.ts"],
  ["src//a.ts", "src/a.ts"],
  ["/w/app/../app/a.ts", "a.ts"],
  ["src/a#b.ts", "src/a#b.ts"],
  ["../x", undefined],
  ["src/../../x", undefined],
  ["/w/app2/a.ts", undefined],
  ["/w/app", undefined],
  [".", undefined],
  ["", undefined],
  ["/etc/passwd", undefined],
  ["~/a.ts", undefined],
  [".git/config", undefined],
  ["a\\u{202e}b.ts", undefined],
  ["a\u202eb.ts", undefined],
  ["a.ts\nrm b", undefined],
  ["a\0b", undefined],
  ["\\\\evil\\share", undefined],
  ["//host/share", undefined],
  ["C:\\a.ts", undefined],
  ["c:/w/app/a.ts", undefined],
  ["file:///w/app/a.ts", undefined],
])("inside: %j is %j", (path, within) => {
  expect(inside("/w/app", path)).toBe(within);
  expect(inside("/w/app/", path)).toBe(within);
});

beforeAll(() => {
  // CodeMirror measures text, which jsdom cannot.
  Object.defineProperties(Range.prototype, {
    getClientRects: { configurable: true, value: () => [] },
    getBoundingClientRect: { configurable: true, value: () => new DOMRect() },
  });
});
const writeText = vi.fn((_text: string) => Promise.resolve());
let pane = 7000;
beforeEach(() => {
  sizedList({ width: 800, height: 600, row: 100 });
  useAgentsUi.setState({ detailTabs: {} });
  useToasts.setState({ items: [] });
  vi.mocked(openFile).mockClear();
  writeText.mockClear();
  vi.stubGlobal("navigator", { ...navigator, clipboard: { writeText } });
  pane++;
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  window.history.replaceState(null, "", "/");
});

const WORK = "/w/app";
const code = Array.from({ length: 30 }, (_, i) => `줄 ${i + 1}`).join("\n");
const answer = (text: string) => row(1, { kind: "answer", text, questions: [] });
/** Each test has its own task: what was opened is remembered for the window. */
let tasks = 0;

/** `contents`: the files of the folder, which answers when `held` is over. */
async function detail(
  over: Partial<AgentTask>,
  rows: TimelineItem[],
  { popout = false, inPane = true, contents = {} as Record<string, string>, held = Promise.resolve() } = {},
) {
  const task: AgentTask = { ...chatTask(`files${++tasks}`), workdir: WORK, ...over };
  const { id } = task;
  openedOf(id).clear();
  const wire = new AutoWire({ trustNotRequired: true });
  Object.assign(wire.handlers, {
    "projects.list": () => ({ rev: "1", items: [] }),
    "agents.list": () => ({ rev: "1", items: [task] }),
    "agents.get": () => task,
    "agents.timeline": () => ({ items: rows, change: 1, more: false }),
    "agents.conversation": () => conversation(id),
    "folders.open": () => view("v1", WORK),
    "folders.tree": ({ dir }: { dir: string }) =>
      page(
        ...(dir
          ? ([["a.ts", "file"]] as const)
          : ([
              ["src", "directory"],
              ["b.ts", "file"],
            ] as const)
        ).map(([name, kind]) => [name, kind] as [string, "file" | "directory"]),
      ),
  });
  const send = wire.send.bind(wire);
  // A file that is not there answers with an error, which a handler cannot.
  wire.send = (frame) => {
    send(frame);
    const {
      id: request,
      method,
      params,
    } = wire.sent.at(-1) as { id: string; method?: string; params: { path: string } };
    if (method !== "folders.read") return;
    const text = contents[params.path];
    const reply = text === undefined ? { error: { code: "folders.entry_not_found" } } : { result: file(text) };
    void held.then(() => wire.deliver({ type: "response", id: request, ...reply }));
  };
  function Detail() {
    return <AgentDetail id={id} data={useAgentsData()} popout={popout} />;
  }
  render(
    <RpcProvider client={wire.client}>
      <TooltipProvider>
        <AgentDataProvider>
          <ProjectDataProvider>
            <PaneContext.Provider value={{ id: inPane ? pane : undefined, active: true, holdsFocus: () => true }}>
              <Detail />
            </PaneContext.Provider>
          </ProjectDataProvider>
        </AgentDataProvider>
      </TooltipProvider>
    </RpcProvider>,
  );
  await screen.findByRole("log");
  return wire;
}
const go = async (tab: string) => act(async () => fireEvent.click(screen.getByRole("tab", { name: tab })));
const press = async (name: string) => {
  const button = await screen.findByRole("button", { name });
  await act(async () => fireEvent.click(button));
};
const shown = (path: string) => screen.findByRole("textbox", { name: path });
const editor = async (path: string) => EditorView.findFromDOM(await shown(path))!;
const tab = () => screen.getByRole("tab", { selected: true }).textContent;
const reads = (wire: AutoWire) => wire.requests("folders.read").map((each) => (each.params as { path: string }).path);

const link = answer("[src/a.ts](src/a.ts:12)");
const contents = { "src/a.ts": code, "b.ts": code };

test("a file of a project task is opened in the editor, at its line", async () => {
  await detail({ location: "project", projectId: "a" }, [link]);
  await press("src/a.ts");
  expect(openFile).toHaveBeenCalledWith(
    { root: "project:a", path: "src/a.ts" },
    { place: "preview", show: "focus", location: { line: 12, column: 1 } },
  );
  expect(tab()).toBe("대화");
});

test("a file of a task with its own folder is shown in [파일], at its line", async () => {
  const wire = await detail({ location: "worktree" }, [link], { contents });
  await press("src/a.ts");
  expect(openFile).not.toHaveBeenCalled();
  expect(tab()).toBe("파일");
  const { state } = await editor("src/a.ts");
  expect(state.doc.lineAt(state.selection.main.from).number).toBe(12);
  expect(state.sliceDoc(state.selection.main.from, state.selection.main.to)).toBe("줄 12");
  expect(new Set(reads(wire))).toEqual(new Set(["src/a.ts"]));
  // The folders above it are open, and it is the one that is chosen.
  expect(await screen.findByRole("button", { name: "a.ts" })).toHaveAttribute("aria-current", "true");
});

test("a popout has no editor: a project's file is shown in [파일] as well", async () => {
  window.history.replaceState(null, "", "/popout/agent/a");
  await detail({ location: "project", projectId: "a" }, [link], { contents, popout: true, inPane: false });
  await press("src/a.ts");
  expect(openFile).not.toHaveBeenCalled();
  expect(tab()).toBe("파일");
  expect(await shown("src/a.ts")).toBeInTheDocument();
});

test("a line is gone to also where the file was read further down before", async () => {
  vi.spyOn(Element.prototype, "scrollHeight", "get").mockReturnValue(5000);
  await detail({ location: "worktree" }, [link], { contents });
  await go("파일");
  await press("src");
  await press("a.ts");
  const before = (await editor("src/a.ts")).scrollDOM;
  before.scrollTop = 500;
  fireEvent.scroll(before);
  await go("대화");
  await go("파일");
  expect((await editor("src/a.ts")).scrollDOM.scrollTop).toBe(500);
  await go("대화");
  await press("src/a.ts");
  const { scrollDOM, state } = await editor("src/a.ts");
  expect(state.doc.lineAt(state.selection.main.from).number).toBe(12);
  await act(() => new Promise((done) => setTimeout(done, 50)));
  expect(scrollDOM.scrollTop).toBe(0);
});

test("a line is looked for in the file as it is now", async () => {
  const now: Record<string, string> = { "src/a.ts": "옛 글" };
  await detail({ location: "worktree" }, [link], { contents: now });
  await go("파일");
  await press("src");
  await press("a.ts");
  await shown("src/a.ts");
  await go("대화");
  now["src/a.ts"] = code;
  await press("src/a.ts");
  await waitFor(async () => {
    const { state } = await editor("src/a.ts");
    expect(state.sliceDoc(state.selection.main.from, state.selection.main.to)).toBe("줄 12");
  });
});

test("an_opened_file_is_handled_once", async () => {
  await detail({ location: "worktree" }, [link], { contents });
  await press("src/a.ts");
  await shown("src/a.ts");
  await press("b.ts");
  await shown("b.ts");
  await go("대화");
  await go("파일");
  expect(await shown("b.ts")).toBeInTheDocument();
  // Asked for once more it is shown again.
  await go("대화");
  await press("src/a.ts");
  expect(await shown("src/a.ts")).toBeInTheDocument();
});

test("without a pane an opened file is not opened again either", async () => {
  await detail({ location: "worktree" }, [link], { contents, inPane: false });
  await press("src/a.ts");
  await shown("src/a.ts");
  await go("대화");
  await go("파일");
  await screen.findByRole("button", { name: "b.ts" });
  expect(screen.queryByRole("textbox", { name: "src/a.ts" })).not.toBeInTheDocument();
});

test("a path as written comes before the one without its fragment", async () => {
  const rows = [answer("[하나](a.md#usage) [둘](c#.md#x)")];
  const wire = await detail({ location: "worktree" }, rows, { contents: { "a.md": "가", "c#.md#x": "다" } });
  await press("하나");
  expect(await shown("a.md")).toBeInTheDocument();
  expect(reads(wire)[0]).toBe("a.md#usage");
  await go("대화");
  await press("둘");
  expect(await shown("c#.md#x")).toBeInTheDocument();
});

test("a reader who has gone elsewhere is not pulled to a file that was looked for", async () => {
  for (const place of [{ location: "worktree" }, { location: "project", projectId: "a" }] as const) {
    let answer = () => {};
    const held = new Promise<void>((done) => {
      answer = done;
    });
    const rows = [row(1, { kind: "answer", text: "[하나](a.md#usage)", questions: [] })];
    const wire = await detail(place, rows, { contents: { "a.md": "가" }, held });
    await press("하나");
    await waitFor(() => expect(reads(wire)).toEqual(["a.md#usage"]));
    await go("커밋");
    await act(async () => {
      answer();
      await new Promise((done) => setTimeout(done, 20));
    });
    expect(tab()).toBe("커밋");
    expect(openFile).not.toHaveBeenCalled();
    cleanup();
  }
});

test("what is outside the work folder is copied and not opened", async () => {
  const rows = [answer("[밖](../x%0Arm) [공유](\\\\\\\\evil/share.md)")];
  const wire = await detail({ location: "worktree" }, rows);
  await press("밖");
  // As text: a line break that is pasted into a shell runs a command.
  await waitFor(() => expect(writeText).toHaveBeenCalledWith("../x\\u{a}rm"));
  expect(useToasts.getState().items.map((each) => each.title)).toEqual([
    "작업 폴더 밖이라 열지 않고 경로를 복사했습니다",
  ]);
  expect(tab()).toBe("대화");
  expect(openFile).not.toHaveBeenCalled();
  expect(wire.requests("folders.open")).toHaveLength(0);
});

const edit = row(1, {
  kind: "files",
  files: [{ path: "/w/app/src/a.ts", change: { type: "edit" }, diff: "-a\n+b", leftOut: 0 }],
  more: 0,
  status: "done",
});

test("a change is shown in [변경] when the task has a base branch", async () => {
  const wire = await detail({ location: "worktree" }, [edit]);
  await press("수정 src/a.ts +1 −1 완료");
  await press("변경 보기");
  expect(tab()).toBe("변경");
  await waitFor(() => expect(wire.requests("agents.changes")).toHaveLength(1));
  await act(async () =>
    wire.reply("agents.changes", {
      base: "main",
      ahead: 0,
      behind: 0,
      headOid: "h",
      baseOid: "b",
      prefix: "",
      files: ["other.ts", "src/a.ts"].map((path) => ({
        path,
        oldPath: null,
        status: "modified",
        added: 1,
        removed: 1,
      })),
    }),
  );
  await waitFor(() => expect(wire.requests("agents.patch").length).toBeGreaterThan(0));
  for (const { params } of wire.requests("agents.patch")) expect(params).toMatchObject({ path: "src/a.ts" });
});

test("without a base branch there is no [변경 보기]", async () => {
  await detail({ location: "directory", projectId: null, baseBranch: null }, [edit]);
  await press("수정 src/a.ts +1 −1 완료");
  expect(screen.getByRole("button", { name: "/w/app/src/a.ts" })).toBeInTheDocument();
  expect(screen.queryByRole("button", { name: "변경 보기" })).not.toBeInTheDocument();
});
