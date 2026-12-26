import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { RpcProvider } from "../../../rpc/RpcProvider";
import type { StartSource } from "../../../shell/startSource";
import type { NoteTaskInfo } from "../../notes/noteTask";
import { useCurrentProject } from "../../projects/store";
import { projects } from "../../projects/test-wire";
import { trustPreview } from "../../projects/trust-fixtures";
import { AgentDataProvider } from "../AgentData";
import { NewTaskDialog } from "../NewTaskDialog";
import { profiles, task } from "../test-fixtures";
import { type AgentDraft, useAgentsUi } from "../ui";
import { StartWire } from "./start-wire";
import { useStartDraft } from "./startDraft";

const antigravity = { ...profiles[0]!, id: "antigravity", label: "Antigravity", hooks: "antigravity" as const };
const STORAGE = "devbox.startDraft";

beforeEach(() => {
  Object.defineProperty(HTMLElement.prototype, "scrollIntoView", { configurable: true, value: vi.fn() });
  useStartDraft.getState().clear();
  localStorage.clear();
  useCurrentProject.getState().set(undefined);
});
afterEach(() => useAgentsUi.getState().setCreating(false));

function Host({ created }: { created: (id: string) => void }) {
  const { creating, setCreating } = useAgentsUi();
  return <NewTaskDialog open={creating} onOpenChange={setCreating} onCreated={created} />;
}

interface Options {
  filled?: AgentDraft;
  source?: StartSource | null;
  scope?: string;
  items?: typeof projects | null | "fail";
  tasks?: ReturnType<typeof task>[];
  answers?: StartWire["answers"];
}
/** Opens the form the way the app does: the request is in place before the form mounts. */
async function open({ filled, source = null, scope, items = projects, tasks, answers }: Options = {}) {
  useCurrentProject.getState().set(scope);
  useAgentsUi.getState().setCreating(true, filled, source);
  const wire = new StartWire({});
  Object.assign(wire.answers, answers);
  const created = vi.fn();
  const view = render(
    <RpcProvider client={wire.client}>
      {tasks ? (
        <AgentDataProvider>
          <Host created={created} />
        </AgentDataProvider>
      ) : (
        <Host created={created} />
      )}
    </RpcProvider>,
  );
  const lists = async () => {
    await waitFor(() => expect(wire.requests("agents.profiles").length).toBeGreaterThan(0));
    await act(async () => {
      wire.reply("agents.profiles", { items: [...profiles, antigravity] });
      if (items === "fail") wire.fail("projects.list");
      else if (items) wire.reply("projects.list", { rev: "1", items });
      if (tasks) wire.reply("agents.list", { rev: "1", items: tasks, nextCursor: null });
    });
  };
  // While the form asks about a written draft, it reads nothing yet.
  if (!screen.queryByRole("dialog", { name: "쓰던 초안을 바꿀까요?" })) await lists();
  return { wire, created, view, lists };
}
const prompt = () => screen.getByLabelText("지시문");
const startButton = () => screen.getByRole("button", { name: "시작" });
const place = (name: string) => screen.getByRole("radio", { name });
const stored = () => JSON.parse(localStorage.getItem(STORAGE) ?? "null")?.state?.draft;
async function start(wire: StartWire, count = 1) {
  await waitFor(() => expect(startButton()).toBeEnabled());
  await userEvent.click(startButton());
  await waitFor(() => expect(wire.starts()).toHaveLength(count));
  return wire.starts()[count - 1]!;
}
async function answer(wire: StartWire, error?: object) {
  await act(async () => {
    const id = wire.request("agents.start", -1).id;
    wire.deliver(error ? { type: "response", id, error } : { type: "response", id, result: task("new", "preparing") });
  });
}

test("the instruction has the first focus and nothing is stored by opening and closing", async () => {
  await open();
  expect(prompt()).toHaveFocus();
  await userEvent.click(screen.getByRole("button", { name: "닫기" }));
  expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  expect(localStorage.getItem(STORAGE)).toBeNull();
});

test.each([
  ["no project", []],
  ["a failed list", "fail"],
] as const)("with %s a new folder of its own still starts", async (_, items) => {
  const { wire, created } = await open({ items: items as "fail" });
  expect(place("독립 폴더")).toBeChecked();
  expect(screen.getByText("새 폴더를 만들어 시작합니다. 작업을 끝내도 폴더는 남습니다.")).toBeVisible();
  if (items === "fail") expect(await screen.findByText("프로젝트 목록을 불러오지 못했습니다.")).toBeVisible();
  const sent = await start(wire);
  expect(sent).toMatchObject({ target: { kind: "managed", projectId: null }, title: null, prompt: "" });
  expect(sent.requestId).toMatch(/^[A-Za-z0-9_-]{1,128}$/);
  await answer(wire);
  expect(created).toHaveBeenCalledWith("new");
});

test("a list still loading does not hold back a folder, and the link is sent as it is", async () => {
  const { wire } = await open({ items: null, source: { kind: "folder", path: "/srv/app" }, scope: "a" });
  expect(await start(wire)).toMatchObject({ target: { kind: "directory", path: "/srv/app", projectId: "a" } });
});

test("a linked project that the list does not have is sent as none", async () => {
  const { wire } = await open({ filled: { prompt: "p", kind: "managed", projectId: "gone" } });
  expect(screen.queryByText("초안의 프로젝트가 목록에 없습니다.")).not.toBeInTheDocument();
  expect(await start(wire)).toMatchObject({ target: { kind: "managed", projectId: null } });
});

test("the active shell's folder is asked for once and chosen", async () => {
  const { wire } = await open({
    source: { kind: "terminal", id: "t1" },
    scope: "a",
    answers: { "terminal.current_directory": () => ({ result: { path: "/home/me/code" } }) },
  });
  expect(await screen.findByText("~/code")).toBeVisible();
  expect(place("폴더 선택")).toBeChecked();
  expect(screen.getByText("고른 폴더에서 바로 시작합니다.")).toBeVisible();
  expect(wire.requests("terminal.current_directory")).toHaveLength(1);
  expect(await start(wire)).toMatchObject({
    target: { kind: "directory", path: "/home/me/code", projectId: "a" },
  });
});

test("without an active folder the chosen project's work folder is offered", async () => {
  const { wire } = await open({ scope: "a" });
  expect(place("작업 폴더")).toBeChecked();
  expect(screen.getByText("Git 작업 폴더와 새 브랜치를 만들어 시작합니다.")).toBeVisible();
  expect(await start(wire)).toMatchObject({
    target: { kind: "worktree", projectId: "a", baseBranch: null, branch: null },
  });
});

test("an unanswered or failed shell lookup blocks the start until a place is picked", async () => {
  const { wire } = await open({ source: { kind: "terminal", id: "t1" } });
  expect(screen.getByText("셸의 폴더를 확인하는 중…")).toBeVisible();
  expect(startButton()).toBeDisabled();
  await waitFor(() => expect(wire.requests("terminal.current_directory")).toHaveLength(1));
  await act(async () =>
    wire.deliver({
      type: "response",
      id: wire.request("terminal.current_directory").id,
      error: { code: "terminal.not_found", detail: { id: "t1" } },
    }),
  );
  expect(screen.getByText(/다른 위치를 고르거나/)).toBeVisible();
  expect(startButton()).toBeDisabled();
  await userEvent.type(prompt(), "{Control>}{Enter}{/Control}");
  expect(wire.starts()).toHaveLength(0);
  await userEvent.click(place("독립 폴더"));
  expect(startButton()).toBeEnabled();
});

test("a late terminal folder cannot overwrite another window's handover", async () => {
  const { wire, view } = await open({ source: { kind: "terminal", id: "t1" } });
  await waitFor(() => expect(wire.requests("terminal.current_directory")).toHaveLength(1));
  fireEvent.change(prompt(), { target: { value: "내 글" } });
  const newer = { ...stored(), requestId: "other", profile: "codex", handover: { from: "c" }, prompt: "다른 창" };
  localStorage.setItem(STORAGE, JSON.stringify({ state: { draft: newer }, version: 0 }));
  await act(async () => wire.reply("terminal.current_directory", { path: "/late" }));
  expect(stored()).toEqual(newer);
  await screen.findByText("쓰던 초안을 바꿀까요?");
  fireEvent.click(screen.getByText("초안 열기"));
  expect(prompt()).toHaveValue("다른 창");
  view.unmount();
});
test("a late answer about the shell does not undo a place the user picked", async () => {
  const { wire } = await open({ source: { kind: "terminal", id: "t1" } });
  await waitFor(() => expect(wire.requests("terminal.current_directory")).toHaveLength(1));
  await userEvent.click(place("독립 폴더"));
  await act(async () => wire.reply("terminal.current_directory", { path: "/late" }));
  // A reconnect does not ask again for a place the user has left.
  await reconnect(wire);
  expect(wire.requests("terminal.current_directory")).toHaveLength(1);
  expect(place("독립 폴더")).toBeChecked();
  expect(stored()).toMatchObject({ kind: "managed" });
});

test("[폴더 바꾸기] takes ~ under home, refuses a relative path and returns to the instruction", async () => {
  const { wire } = await open();
  await userEvent.click(place("폴더 선택"));
  expect(startButton()).toBeDisabled();
  await userEvent.click(screen.getByRole("button", { name: "폴더 바꾸기" }));
  const field = await screen.findByLabelText("폴더");
  await userEvent.clear(field);
  await userEvent.type(field, "x{Enter}");
  expect(await screen.findByText("/ 또는 ~로 시작하는 폴더 경로를 입력해 주세요.")).toBeVisible();
  expect(screen.getByRole("dialog", { name: "폴더 선택" })).toBeInTheDocument();
  await userEvent.clear(field);
  await userEvent.type(field, "~/x{Control>}{Enter}{/Control}");
  await userEvent.type(field, "{Enter}");
  await waitFor(() => expect(screen.queryByRole("dialog", { name: "폴더 선택" })).not.toBeInTheDocument());
  await waitFor(() => expect(prompt()).toHaveFocus());
  expect(screen.getByText("~/x")).toBeVisible();
  // Confirming the folder starts nothing.
  expect(wire.starts()).toHaveLength(0);
  expect(await start(wire)).toMatchObject({ target: { kind: "directory", path: "/home/me/x", projectId: null } });
});

test("a folder the daemon refuses is explained under the folder", async () => {
  const { wire } = await open({ source: { kind: "folder", path: "/nope" } });
  await start(wire);
  await answer(wire, { code: "agents.folder_invalid", detail: { path: "/nope" } });
  const alert = await screen.findByRole("alert");
  expect(alert).toHaveTextContent("폴더를 열 수 없습니다: /nope");
  expect(alert.closest("fieldset")).not.toBeNull();
  expect(screen.getAllByRole("alert")).toHaveLength(1);
});

test.each([
  ["/w/fix", true],
  ["/w/fix/src", true],
  ["/w/fix-2", false],
])("the folder %s says whether it shares an open task's branch: %s", async (path, shared) => {
  await open({
    source: { kind: "folder", path },
    tasks: [{ ...task("w"), title: "로그인", workdir: "/w/fix" }],
  });
  const note = "작업 로그인의 작업 폴더입니다. 같은 브랜치를 함께 고칩니다.";
  await waitFor(() => expect(startButton()).toBeEnabled());
  if (shared) expect(await screen.findByText(note)).toBeVisible();
  else expect(screen.queryByText(note)).not.toBeInTheDocument();
});

const LOST = "시작했는지 확인하지 못했습니다. 연결된 뒤 [시작]을 다시 누르면, 이미 시작한 작업은 그대로 엽니다.";
async function reconnect(wire: StartWire) {
  await act(async () => wire.close());
  await act(async () => wire.connect());
  await waitFor(() => expect(wire.client.state).toBe("ready"));
}

test("after a lost answer, closing and reloading, [시작] sends the same request again", async () => {
  const { wire } = await open();
  await userEvent.type(prompt(), "fix it");
  const first = await start(wire);
  await act(async () => wire.close());
  expect(await screen.findByRole("alert")).toHaveTextContent(LOST);
  await act(async () => wire.connect());
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  expect(wire.starts()).toHaveLength(1);
  expect(await start(wire, 2)).toEqual(first);
  await reconnect(wire);
  await userEvent.click(screen.getByRole("button", { name: "닫기" }));
  act(() => useAgentsUi.getState().setCreating(true, undefined, null));
  expect(prompt()).toHaveValue("fix it");
  expect(await start(wire, 3)).toEqual(first);
});

test.each(["", "첫 글"])("a failed draft write reopens the local text over %j", async (prefix) => {
  await open();
  if (prefix) fireEvent.change(prompt(), { target: { value: prefix } });
  const before = localStorage.getItem(STORAGE);
  const write = vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw new Error("storage full");
  });
  try {
    fireEvent.change(prompt(), { target: { value: "첫 글 뒤" } });
    fireEvent.change(prompt(), { target: { value: "첫 글 뒤에 쓴 지시" } });
    expect(localStorage.getItem(STORAGE)).toBe(before);
    fireEvent.click(screen.getByRole("button", { name: "닫기" }));
    act(() => useAgentsUi.getState().setCreating(true, undefined, null));
    expect(prompt()).toHaveValue("첫 글 뒤에 쓴 지시");
    expect(screen.queryByText("쓰던 초안을 바꿀까요?")).toBeNull();
  } finally {
    write.mockRestore();
  }
  const local = useStartDraft.getState().draft!;
  const other = JSON.stringify({ state: { draft: { ...local, prompt: "다른 창에서 쓴 글" } }, version: 0 });
  localStorage.setItem(STORAGE, other);
  act(() => window.dispatchEvent(new StorageEvent("storage", { key: STORAGE, newValue: other })));
  fireEvent.change(prompt(), { target: { value: "여기서 더 쓴 지시" } });
  expect(await screen.findByText("쓰던 초안을 바꿀까요?")).toBeVisible();
  expect(localStorage.getItem(STORAGE)).toBe(other);
  fireEvent.click(screen.getByRole("button", { name: "바꾸기" }));
  expect(stored().prompt).toBe("여기서 더 쓴 지시");
});

test("a lost reuse refusal keeps the second draft when the first start is found", async () => {
  const { wire, created } = await open();
  fireEvent.change(prompt(), { target: { value: "먼저 보낸 글" } });
  const first = await start(wire);
  await reconnect(wire);
  fireEvent.change(prompt(), { target: { value: "다시 쓴 글" } });
  expect(await start(wire, 2)).toMatchObject({ requestId: first.requestId, prompt: "다시 쓴 글" });
  await reconnect(wire);
  wire.answers["agents.started"] = () => ({ result: { id: "first", same: false } });
  await userEvent.click(startButton());
  await waitFor(() => expect(wire.requests("agents.started")).toHaveLength(1));
  expect(wire.request("agents.started").params).toEqual(wire.starts()[1]);
  expect(created).not.toHaveBeenCalled();
  expect(prompt()).toHaveValue("다시 쓴 글");
  expect(stored().prompt).toBe("다시 쓴 글");
  expect(screen.getByText(/먼저 보낸 내용으로 시작된 작업이 있습니다/)).toBeVisible();
  await userEvent.click(screen.getByRole("button", { name: "열기" }));
  expect(created).toHaveBeenCalledWith("first");
  expect(stored().prompt).toBe("다시 쓴 글");
  expect(wire.starts()).toHaveLength(2);
});

test("the request survives a reload of the window", async () => {
  const before = await open();
  await userEvent.type(prompt(), "fix it");
  const first = await start(before.wire);
  before.view.unmount();
  const saved = localStorage.getItem(STORAGE)!;
  useStartDraft.setState({ draft: undefined });
  localStorage.setItem(STORAGE, saved);
  await act(async () => useStartDraft.persist.rehydrate());
  const { wire } = await open();
  expect(prompt()).toHaveValue("fix it");
  expect(await start(wire)).toEqual(first);
});

test("success clears the draft, and the next request is a new one", async () => {
  const { wire } = await open();
  await userEvent.type(prompt(), "one");
  const first = await start(wire);
  await answer(wire);
  expect(useStartDraft.getState().draft).toBeUndefined();
  act(() => useAgentsUi.getState().setCreating(true, undefined, null));
  expect(prompt()).toHaveValue("");
  expect((await start(wire, 2)).requestId).not.toBe(first.requestId);
});

test("a refused request keeps its number after an edit, a reused one keeps it until the next change", async () => {
  const { wire } = await open();
  await userEvent.type(prompt(), "one");
  const first = await start(wire);
  await answer(wire, { code: "agents.tool_missing", detail: { command: "claude" } });
  await userEvent.type(prompt(), " two");
  const second = await start(wire, 2);
  expect(second).toMatchObject({ requestId: first.requestId, prompt: "one two" });
  await answer(wire, { code: "agents.request_reused", detail: { title: "이미 있는 작업" } });
  expect(await screen.findByRole("alert")).toHaveTextContent("이 요청으로 이미 시작한 작업이 있습니다: 이미 있는 작업");
  expect(screen.getByRole("alert")).toHaveTextContent("그 작업은 목록에서 여세요");
  // Pressing again without a change must not start a second task.
  expect((await start(wire, 3)).requestId).toBe(first.requestId);
  await answer(wire, { code: "agents.request_reused", detail: { title: "이미 있는 작업" } });
  await userEvent.type(prompt(), "!");
  expect((await start(wire, 4)).requestId).not.toBe(first.requestId);
});

test("[비우기] drops the stored draft and returns to the first place", async () => {
  await open({ scope: "a" });
  await userEvent.click(place("독립 폴더"));
  await userEvent.type(prompt(), "x");
  expect(stored()).toMatchObject({ kind: "managed", prompt: "x" });
  await userEvent.click(screen.getByRole("button", { name: "비우기" }));
  expect(localStorage.getItem(STORAGE) === null || stored() === undefined).toBe(true);
  expect(place("작업 폴더")).toBeChecked();
  expect(prompt()).toHaveValue("");
});

test.each([
  "not json",
  JSON.stringify({ state: { draft: { prompt: 3 } }, version: 0 }),
  JSON.stringify({ state: { draft: { requestId: "r", kind: "elsewhere" } }, version: 0 }),
])("a broken stored value (%s) does not break the dialog", async (value) => {
  localStorage.setItem(STORAGE, value);
  await act(async () => useStartDraft.persist.rehydrate());
  await open();
  expect(prompt()).toHaveValue("");
  expect(place("독립 폴더")).toBeChecked();
});

test("a filled opener asks before replacing a written draft", async () => {
  const first = await open();
  await userEvent.type(prompt(), "mine");
  const mine = stored();
  first.view.unmount();
  const second = await open({ filled: { prompt: "theirs", kind: "managed" } });
  expect(screen.getByRole("dialog", { name: "쓰던 초안을 바꿀까요?" })).toBeInTheDocument();
  await userEvent.click(screen.getByRole("button", { name: "초안 열기" }));
  await second.lists();
  expect(prompt()).toHaveValue("mine");
  expect(stored()).toEqual(mine);
  second.view.unmount();
  const third = await open({ filled: { prompt: "theirs", kind: "managed" } });
  await userEvent.click(screen.getByRole("button", { name: "바꾸기" }));
  await third.lists();
  expect(prompt()).toHaveValue("theirs");
  expect(stored()).toMatchObject({ prompt: "theirs" });
  expect(stored().requestId).not.toBe(mine.requestId);
});

const CUT = { line: 871, lines: 1204 };
const ENDS = "지시문은 64 KiB까지라 1,204줄 가운데 871번째 줄에서 끝납니다.";
test.each<[NoteTaskInfo, string]>([
  [{ title: "장애 기록", whole: true }, "고른 글이 없어 ‘장애 기록’ 전체를 넣었습니다."],
  [{ title: "장애 기록", whole: true, cut: CUT }, `고른 글이 없어 ‘장애 기록’을 처음부터 넣었습니다. ${ENDS}`],
  [{ title: "메모", whole: true, cut: CUT }, `고른 글이 없어 ‘메모’를 처음부터 넣었습니다. ${ENDS}`],
  [{ title: "장애 기록", whole: false, cut: CUT }, `고른 글이 길어 다 넣지 못했습니다. ${ENDS}`],
])("a draft from a note says which part of it is there (%o)", async (note, said) => {
  const { wire } = await open({ filled: { prompt: "첫 줄\n끝 줄", truncated: !!note.cut, note } });
  expect(screen.getByText(said)).toBeVisible();
  const end = screen.queryByRole("button", { name: "끝난 곳 보기" });
  if (!note.cut) expect(end).toBeNull();
  else {
    (prompt() as HTMLTextAreaElement).setSelectionRange(0, 0);
    vi.spyOn(prompt(), "scrollHeight", "get").mockReturnValue(9000);
    await userEvent.click(end!);
    expect(prompt()).toHaveFocus();
    expect(prompt().scrollTop).toBe(9000);
    expect((prompt() as HTMLTextAreaElement).selectionStart).toBe("첫 줄\n끝 줄".length);
  }
  expect(wire.requests("agents.start")).toHaveLength(0);
});

test("a selected part of a note that went in whole says nothing", async () => {
  await open({ filled: { prompt: "고른 글", truncated: false, note: { title: "장애 기록", whole: false } } });
  expect(prompt()).toHaveValue("고른 글");
  expect(screen.queryByText(/고른 글이/)).toBeNull();
});

test("a template in place of the note's text takes away what was said of the note", async () => {
  const note = { title: "장애 기록", whole: true, cut: CUT };
  await open({
    filled: { prompt: "본문", truncated: true, note, kind: "project", projectId: "a" },
    answers: { "projects.prompts": () => ({ result: { items: [{ name: "bugfix", body: "버그 고치기" }] } }) },
  });
  expect(screen.getByText(/고른 글이 없어/)).toBeVisible();
  await userEvent.click(await screen.findByRole("button", { name: "템플릿: bugfix" }));
  expect(prompt()).toHaveValue("버그 고치기");
  expect(screen.queryByText(/64 KiB/)).toBeNull();
});

test("what a draft says of its note is there after a reload, and goes with the text", async () => {
  const note = { title: "장애 기록", whole: true };
  const before = await open({ filled: { prompt: "본문", truncated: false, note } });
  await userEvent.type(prompt(), " 고침");
  before.view.unmount();
  const saved = localStorage.getItem(STORAGE)!;
  const reload = async (value: string) => {
    useStartDraft.setState({ draft: undefined });
    localStorage.setItem(STORAGE, value);
    await act(async () => useStartDraft.persist.rehydrate());
    return open();
  };
  const { view } = await reload(saved);
  expect(prompt()).toHaveValue("본문 고침");
  expect(screen.getByText("고른 글이 없어 ‘장애 기록’ 전체를 넣었습니다.")).toBeVisible();
  view.unmount();

  // One stored by an older app, or damaged, opens with its text.
  for (const other of [undefined, { title: 3 }, { title: "장애 기록", whole: true, cut: { line: "x" } }]) {
    const parsed = JSON.parse(saved);
    parsed.state.draft.note = other;
    const next = await reload(JSON.stringify(parsed));
    expect(prompt()).toHaveValue("본문 고침");
    expect(screen.queryByText(/고른 글이 없어/)).toBeNull();
    next.view.unmount();
  }
  await reload(saved);
  await userEvent.click(screen.getByRole("button", { name: "비우기" }));
  expect(screen.queryByText(/고른 글이 없어/)).toBeNull();
});

test("Antigravity starts in a folder of its own like the other tools", async () => {
  localStorage.setItem("devbox.lastProfile", "antigravity");
  await open();
  await waitFor(() => expect(screen.getByRole("combobox", { name: "도구" })).toHaveTextContent("Antigravity"));
  expect(screen.queryByText(/아직 작업 폴더에서만/)).not.toBeInTheDocument();
  expect(startButton()).toBeEnabled();
  expect(place("독립 폴더")).toBeChecked();
});

test("a tool started in a folder of its own is remembered for everywhere only", async () => {
  localStorage.setItem("devbox.newTask.lastProfile.a", "claude");
  localStorage.setItem("devbox.lastProfile", "codex");
  const { wire } = await open({ filled: { prompt: "p", kind: "managed", projectId: "a" } });
  expect((await start(wire)).profile).toBe("codex");
  await answer(wire);
  expect(localStorage.getItem("devbox.newTask.lastProfile.a")).toBe("claude");
});

test("a bad title opens [자세히] and an empty one is left to the daemon", async () => {
  await open({ filled: { prompt: "한글 지시", kind: "worktree", projectId: "a", title: "Fix\x07" } });
  const details = screen.getByText("자세히").closest("details")!;
  expect(details).toHaveAttribute("open");
  expect(screen.getByLabelText("제목")).toHaveAccessibleDescription(/제어 문자/);
  expect(startButton()).toBeDisabled();
});

test("an empty title starts without asking for a branch name, even for a Korean instruction", async () => {
  const { wire } = await open({ scope: "a" });
  expect(screen.getByText("자세히").closest("details")).not.toHaveAttribute("open");
  expect(screen.getByLabelText("제목")).toHaveAttribute("placeholder", "비우면 지시문의 첫 줄");
  await userEvent.type(prompt(), "로그인을 고쳐 줘");
  expect(screen.queryByText(/영문이나 숫자가 없어/)).not.toBeInTheDocument();
  expect(await start(wire)).toMatchObject({ title: null });
});

test("only a project's place asks for trust", async () => {
  const folder = await open({ source: { kind: "folder", path: "/srv" }, scope: "a" });
  await start(folder.wire);
  expect(folder.wire.requests("projects.trust_preview")).toHaveLength(0);
  expect(folder.wire.requests("projects.prompts")).toHaveLength(0);
});

test("a declined approval starts nothing and keeps the draft", async () => {
  const { wire } = await open({
    scope: "a",
    answers: { "projects.trust_preview": () => ({ result: trustPreview("a") }) },
  });
  await userEvent.click(place("프로젝트"));
  expect(screen.getByText("프로젝트 폴더에서 바로 시작합니다.")).toBeVisible();
  await userEvent.type(prompt(), "keep me");
  await userEvent.click(startButton());
  await userEvent.click(await screen.findByRole("button", { name: "승인 취소" }));
  expect(screen.queryByRole("dialog", { name: "프로젝트 명령 실행 승인" })).not.toBeInTheDocument();
  expect(screen.getByRole("dialog", { name: "새 에이전트 작업" })).toBeInTheDocument();
  expect(wire.starts()).toHaveLength(0);
  expect(stored()).toMatchObject({ kind: "project", prompt: "keep me" });
});

test("a failure with a title only says nothing after it", async () => {
  await open({
    scope: "a",
    answers: { "projects.prompts": () => ({ error: { code: "projects.unsafe_prompt_path" } }) },
  });
  expect((await screen.findByRole("alert")).textContent).toBe("지시문 템플릿 경로를 안전하게 읽을 수 없습니다.");
});

test("submitting the form itself, as Enter in a lone text field does, starts nothing", async () => {
  const { wire } = await open();
  await waitFor(() => expect(startButton()).toBeEnabled());
  fireEvent.submit(prompt().closest("form")!);
  await act(async () => {});
  // A start stores the draft before it sends.
  expect(stored()).toBeUndefined();
  expect(wire.starts()).toHaveLength(0);
});

/** What another window does: it writes the key, and this window gets the storage event. */
async function otherWindow(draft: object | undefined) {
  if (draft) localStorage.setItem(STORAGE, JSON.stringify({ state: { draft }, version: 0 }));
  else localStorage.removeItem(STORAGE);
  await act(async () => {
    window.dispatchEvent(new StorageEvent("storage", { key: STORAGE, storageArea: localStorage }));
  });
}
const theirs = {
  requestId: "theirs",
  kind: "managed",
  path: "",
  projectId: null,
  profile: null,
  prompt: "written elsewhere",
  title: "",
  baseBranch: "",
  branch: null,
};

test("a draft another window wrote is asked about at the next opening", async () => {
  await otherWindow(theirs);
  await open({ filled: { prompt: "note", kind: "managed" } });
  expect(screen.getByRole("dialog", { name: "쓰던 초안을 바꿀까요?" })).toBeInTheDocument();
});

test("an open form keeps its text, and the next opening reads what another window left", async () => {
  await open();
  await userEvent.type(prompt(), "mine");
  await otherWindow(theirs);
  expect(prompt()).toHaveValue("mine");
  await userEvent.click(screen.getByRole("button", { name: "닫기" }));
  act(() => useAgentsUi.getState().setCreating(true, undefined, null));
  expect(prompt()).toHaveValue("written elsewhere");
  await userEvent.click(screen.getByRole("button", { name: "닫기" }));
  // The other window started it.
  await otherWindow(undefined);
  act(() => useAgentsUi.getState().setCreating(true, undefined, null));
  expect(prompt()).toHaveValue("");
});

test.each([
  ["agents.title_invalid", undefined],
  ["agents.slug_exhausted", undefined],
  ["agents.branch_exists", { branch: "agent/x" }],
])("a refusal that asks for another name (%s) opens [자세히]", async (code, detail) => {
  const { wire } = await open({ scope: "a" });
  const details = () => screen.getByText("자세히").closest("details")!;
  await start(wire);
  expect(details()).not.toHaveAttribute("open");
  await answer(wire, { code, detail });
  await waitFor(() => expect(details()).toHaveAttribute("open"));
  await userEvent.click(screen.getByText("자세히"));
  await waitFor(() => expect(details()).not.toHaveAttribute("open"));
});

test("after a failed refresh the old list does not drop a link it lacks", async () => {
  const { wire } = await open({ filled: { prompt: "p", kind: "managed", projectId: "later" } });
  const sub = wire.sent.find((message) => message.topic === "projects.changed")!;
  await act(async () => wire.deliver({ type: "event", subId: sub.id, rev: "2", payload: { rev: "2" } }));
  await waitFor(() => expect(wire.requests("projects.list")).toHaveLength(2));
  await act(async () => wire.fail("projects.list"));
  expect(await screen.findByText("프로젝트 목록을 불러오지 못했습니다.")).toBeVisible();
  expect(await start(wire)).toMatchObject({ target: { kind: "managed", projectId: "later" } });
});

test("[비우기] also drops the alert of a failed trust check", async () => {
  await open({
    scope: "a",
    answers: { "projects.trust_preview": () => ({ error: { code: "internal" } }) },
  });
  await userEvent.type(prompt(), "x");
  await userEvent.click(startButton());
  expect(await screen.findByRole("alert")).toBeVisible();
  await userEvent.click(screen.getByRole("button", { name: "비우기" }));
  expect(screen.queryByRole("alert")).not.toBeInTheDocument();
});

const LINKED = "지금 연결한 프로젝트";
test.each([
  ["worktree", "프로젝트", false],
  ["managed", "프로젝트 연결", true],
] as const)("an unread list offers the linked project only as a link: %s", async (kind, name, offered) => {
  await open({ items: "fail", filled: { prompt: "p", kind, projectId: "a" } });
  act(() => screen.getByRole("combobox", { name }).focus());
  await userEvent.keyboard("{Enter}");
  await screen.findByRole("listbox");
  expect(!!screen.queryByRole("option", { name: LINKED })).toBe(offered);
});

test("after a failed refresh the draft's project is not called gone", async () => {
  const { wire } = await open({ filled: { prompt: "p", kind: "worktree", projectId: "later" } });
  expect(await screen.findByText("초안의 프로젝트가 목록에 없습니다.")).toBeVisible();
  const sub = wire.sent.find((message) => message.topic === "projects.changed")!;
  await act(async () => wire.deliver({ type: "event", subId: sub.id, rev: "2", payload: { rev: "2" } }));
  await waitFor(() => expect(wire.requests("projects.list")).toHaveLength(2));
  await act(async () => wire.fail("projects.list"));
  await waitFor(() => expect(screen.queryByText("초안의 프로젝트가 목록에 없습니다.")).not.toBeInTheDocument());
});
