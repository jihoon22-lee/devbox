import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { type ComponentProps, StrictMode } from "react";
import { RpcProvider } from "../../rpc/RpcProvider";
import { CommandPalette } from "../../shell/CommandPalette";
import { useCommands } from "../../shell/commands";
import { receiveMainNavigation } from "../../shell/openMain";
import { useToasts } from "../../ui";
import { activePane } from "../../workbench/layout";
import { PaneContext } from "../../workbench/pane";
import { resetWorkbench, useWorkbench } from "../../workbench/store";
import { ProjectWire } from "../projects/test-wire";
import { AgentCommands } from "./AgentCommands";
import { feedOf } from "./chat/feed";
import { useRequested } from "./chat/requested";
import { StatusLine } from "./chat/StatusLine";
import { offerStop } from "./chat/stop";
import type { AgentTask, ToolProfile } from "./model";
import * as model from "./model";
import { chatTask, conversation, profiles, task } from "./test-fixtures";
import { useAgentsUi } from "./ui";

const data = vi.hoisted(() => ({
  tasks: [] as AgentTask[],
  get groups() {
    return model.groupByUrgency(this.tasks, 1);
  },
  profiles: { data: undefined as { items: ToolProfile[] } | undefined },
}));
vi.mock("./AgentData", () => ({ useAgentData: () => data }));
vi.mock("./NewTaskDialog", () => ({ NewTaskDialog: () => null }));

const items = () => useCommands.getState().items;
const ids = () => [...items().keys()];
const commands = (forward?: ComponentProps<typeof AgentCommands>["forward"]) => <AgentCommands forward={forward} />;
/** The task of the pane the commands opened, once. */
const opened = () => {
  const target = activePane(useWorkbench.getState().layout);
  resetWorkbench();
  return target?.kind === "agent" ? target.id : undefined;
};

beforeEach(() => {
  resetWorkbench();
  data.profiles.data = { items: profiles.slice(0, 1) };
});
afterEach(() => {
  cleanup();
  useAgentsUi.getState().setCreating(false);
  useCommands.setState({ items: new Map() });
});

test("a popout forwards only global commands and shortcuts to the latest handler until unmount", () => {
  data.tasks = [task("a", "waiting")];
  const first = vi.fn();
  const second = vi.fn();
  const view = render(commands(first));
  const globals = ["agents.new", "agents.nextWaiting"];
  const past = "agents.history";
  const shortcuts = () => {
    for (const code of ["KeyN", "KeyJ"]) fireEvent.keyDown(window, { code, ctrlKey: true, shiftKey: true });
  };
  for (const forward of [first, second]) {
    view.rerender(commands(forward));
    expect(ids()).toEqual([...globals, "chat.stop", past, "agents.import"]);
    for (const id of [...globals, past]) act(() => items().get(id)!.run());
    shortcuts();
    const sent = [{ newAgent: null }, "agents.nextWaiting"];
    expect(forward.mock.calls).toEqual([...sent, past, ...sent].map((request) => [request]));
  }
  view.unmount();
  expect(ids()).toEqual([]);
  shortcuts();
  expect(first).toHaveBeenCalledTimes(5);
  expect(second).toHaveBeenCalledTimes(5);
  expect(opened()).toBeUndefined();
  expect(useAgentsUi.getState().creating).toBe(false);
});

test("commands_are_the_same_in_three_places", () => {
  data.tasks = [task("r"), task("w", "waiting"), chatTask("i")];
  const named = ["agents.new", "agents.nextWaiting"];
  const labels = () => named.map((id) => items().get(id)?.label);
  const press = (index: number) =>
    fireEvent.keyDown(window, { code: ["KeyN", "KeyJ"][index], ctrlKey: true, shiftKey: true });
  /** What a command leads to: the form with the folder it starts from, or a task. */
  const result = (run: () => void) => {
    act(run);
    const { creating, source } = useAgentsUi.getState();
    act(() => useAgentsUi.getState().setCreating(false));
    return creating ? { form: source } : opened();
  };
  const requests: unknown[] = [];
  const popout = render(commands((request) => requests.push(request)));
  const inPopout = labels();
  named.forEach((id, index) => {
    act(() => items().get(id)!.run());
    press(index);
  });
  popout.unmount();

  render(commands());
  const stop = receiveMainNavigation(vi.fn(), vi.fn());
  try {
    expect(labels()).toEqual(["새 에이전트 작업", "다음 요청이나 새 결과"]);
    expect(inPopout).toEqual(labels());
    named.forEach((id, index) => {
      const sent = requests.slice(index * 2, index * 2 + 2);
      const led = [
        result(() => press(index)),
        result(() => items().get(id)!.run()),
        ...sent.map((detail) =>
          result(() => window.dispatchEvent(new CustomEvent("devbox://open-main", { detail, cancelable: true }))),
        ),
      ];
      expect(led).toEqual(Array(4).fill(index === 0 ? { form: null } : "w"));
    });
  } finally {
    stop();
  }
});

test("the past conversations open from the palette of the main window and of a popout, without a key", () => {
  const sent: unknown[] = [];
  const popout = render(commands((request) => sent.push(request)));
  act(() => items().get("agents.history")!.run());
  popout.unmount();
  render(commands());
  expect(items().get("agents.history")).toMatchObject({ label: "지난 대화" });
  expect(items().get("agents.history")!.keys).toBeUndefined();
  const shown = () => activePane(useWorkbench.getState().layout);
  const page = { kind: "page", name: "agents-history" };
  act(() => items().get("agents.history")!.run());
  expect(shown()).toEqual(page);
  resetWorkbench();
  const stop = receiveMainNavigation(vi.fn(), vi.fn());
  try {
    for (const detail of sent)
      act(() => void window.dispatchEvent(new CustomEvent("devbox://open-main", { detail, cancelable: true })));
    expect(sent).toEqual(["agents.history"]);
    expect(shown()).toEqual(page);
  } finally {
    stop();
  }
});

test("switching to a popout removes task commands atomically and returning restores current local actions", () => {
  data.tasks = [task("a"), task("b")];
  const forward = vi.fn();
  const view = render(commands());
  const published: string[][] = [];
  const off = useCommands.subscribe(() => published.push(ids()));
  try {
    view.rerender(commands(forward));
    const globals = ["agents.new", "agents.nextWaiting", "chat.stop", "agents.history", "agents.import"];
    expect(published).toEqual([globals]);
    data.tasks = [{ ...task("a", "waiting"), title: "변경", profile: "codex" }, task("b", "closed")];
    data.profiles.data = { items: profiles };
    view.rerender(commands(forward));
    expect(published).toEqual([globals]);
    view.rerender(commands());
    expect(published).toEqual([
      globals,
      [...globals, "agents.workspaces", "agents.workflows", "agents.connections", "agents.open.a"],
    ]);
    expect(items().get("agents.workspaces")?.label).toBe("공동 작업 공간");
    expect(items().get("agents.workflows")?.label).toBe("워크플로");
    expect(items().get("agents.connections")?.label).toBe("외부 에이전트");
    expect(items().get("agents.open.a")?.label).toBe("작업으로 이동: 변경 · Codex · 입력 대기");
    items().get("agents.open.a")!.run();
    expect(opened()).toBe("a");
    fireEvent.keyDown(window, { code: "KeyJ", ctrlKey: true, shiftKey: true });
    expect(opened()).toBe("a");
    act(() => items().get("agents.new")!.run());
    expect(opened()).toBeUndefined();
    expect(useAgentsUi.getState().creating).toBe(true);
    expect(forward).not.toHaveBeenCalled();
  } finally {
    off();
  }
});

test.each([500, 1000])("one task change publishes one complete list of %i and reuses the others", (count) => {
  for (let i = 0; i < 30; i++) useCommands.getState().register({ id: `base${i}`, label: "기본", run: vi.fn() });
  data.tasks = Array.from({ length: count }, (_, i) => task(String(i), "idle"));
  const view = render(commands());
  const before = items();
  const published: number[] = [];
  const off = useCommands.subscribe((state) => published.push(state.items.size));
  try {
    data.tasks = [task("0", "running", 2), ...data.tasks.slice(1)];
    view.rerender(commands());
    expect(published).toHaveLength(1);
    expect(published[0]).toBe(count + 38);
    expect(before.get("agents.open.0")?.label).toContain("다음 지시 대기");
    expect(items().get("agents.open.0")?.label).toContain("실행 중");
    for (const [id, command] of before) {
      if (id !== "agents.open.0") expect(items().get(id)).toBe(command);
    }
    items().get("agents.open.0")?.run();
    expect(opened()).toBe("0");
    items().get("agents.open.1")?.run();
    expect(opened()).toBe("1");
    view.unmount();
    expect(published).toEqual([count + 38, 30]);
  } finally {
    off();
  }
});

test("only visible label changes publish, and stable commands use the latest navigation", () => {
  data.profiles.data = undefined;
  data.tasks = [task("a"), task("b", "closed")];
  const view = render(commands());
  const before = items();
  expect(before.get("agents.open.a")?.label).toBe("작업으로 이동: 작업 a · claude · 실행 중");
  const published = vi.fn();
  const off = useCommands.subscribe(published);
  try {
    data.tasks = [task("a", "running", 2), task("c", "closed")];
    view.rerender(commands());
    expect(published).not.toHaveBeenCalled();
    expect(items()).toBe(before);
    before.get("agents.open.a")?.run();
    expect(opened()).toBe("a");

    data.profiles.data = { items: profiles };
    view.rerender(commands());
    expect(items().get("agents.open.a")?.label).toBe("작업으로 이동: 작업 a · Claude Code · 실행 중");
    data.tasks = [{ ...task("a"), title: "변경", profile: "codex", firstInstruction: { delivery: "queued", atMs: 3 } }];
    view.rerender(commands());
    expect(items().get("agents.open.a")?.label).toBe("작업으로 이동: 변경 · Codex · 첫 지시 대기");
    data.tasks = [{ ...task("a"), title: "변경", profile: "codex" }];
    view.rerender(commands());
    expect(items().get("agents.open.a")?.label).toBe("작업으로 이동: 변경 · Codex · 실행 중");
    data.profiles.data = { items: profiles.map((profile) => ({ ...profile })) };
    view.rerender(commands());
    expect(published).toHaveBeenCalledTimes(3);
  } finally {
    off();
  }
});

test("task order drives keyboard selection, keeping unrelated commands on either side", () => {
  useCommands.getState().register({ id: "before", label: "앞", run: vi.fn() });
  data.tasks = [task("a"), task("b"), task("c")];
  const view = render(commands());
  useCommands.getState().register({ id: "after", label: "뒤", run: vi.fn() });
  const a = items().get("agents.open.a");
  data.tasks = [task("c"), task("b", "closed"), task("a"), task("d")];
  view.rerender(commands());
  expect(ids()).toEqual([
    "before",
    "agents.new",
    "agents.nextWaiting",
    "chat.stop",
    "agents.history",
    "agents.import",
    "agents.workspaces",
    "agents.workflows",
    "agents.connections",
    "agents.open.c",
    "agents.open.a",
    "agents.open.d",
    "after",
  ]);
  expect(items().get("agents.open.a")).toBe(a);
  render(<CommandPalette open onOpenChange={() => {}} />);
  const search = screen.getByRole("combobox");
  fireEvent.change(search, { target: { value: "agents.open" } });
  fireEvent.keyDown(search, { key: "ArrowDown" });
  fireEvent.keyDown(search, { key: "Enter" });
  expect(opened()).toBe("a");
});

test("StrictMode keeps the last duplicate and never replaces or removes a newer owner", () => {
  data.tasks = [task("a"), task("b"), task("a", "idle")];
  const view = render(<StrictMode>{commands()}</StrictMode>);
  expect(ids()).toEqual([
    "agents.new",
    "agents.nextWaiting",
    "chat.stop",
    "agents.history",
    "agents.import",
    "agents.workspaces",
    "agents.workflows",
    "agents.connections",
    "agents.open.a",
    "agents.open.b",
  ]);
  expect(items().get("agents.open.a")?.label).toContain("다음 지시 대기");
  const release = useCommands.getState().register({ id: "agents.open.a", label: "다른 등록자", run: vi.fn() });
  const replacement = items().get("agents.open.a");
  for (const state of ["running", "waiting", "closed"] as const) {
    data.tasks = [task("a", state), task("b", state)];
    view.rerender(<StrictMode>{commands()}</StrictMode>);
    expect(items().get("agents.open.a")).toBe(replacement);
  }
  view.unmount();
  expect(ids()).toEqual(["agents.open.a"]);
  release();
  expect(items().size).toBe(0);
});

test("unrelated task updates reuse tool labels until the profile list changes", () => {
  const label = vi.spyOn(model, "toolLabel");
  data.tasks = [task("a"), task("b")];
  const view = render(commands());
  label.mockClear();
  data.tasks = [task("a", "idle"), task("b", "running", 2)];
  view.rerender(commands());
  expect(label).toHaveBeenCalledTimes(1);
  const a = items().get("agents.open.a");
  data.profiles.data = { items: profiles.map((profile) => ({ ...profile, label: "새 도구" })) };
  view.rerender(commands());
  expect(items().get("agents.open.a")).not.toBe(a);
  expect(items().get("agents.open.b")?.label).toContain("새 도구");
});

function palette(query = "") {
  const close = vi.fn();
  render(<CommandPalette open onOpenChange={close} />);
  const input = screen.getByRole("combobox");
  const search = (value: string) => fireEvent.change(input, { target: { value } });
  if (query) search(query);
  return {
    input,
    close,
    search,
    select: (key: string) => fireEvent.keyDown(input, { key }),
    selected: () => document.getElementById(input.getAttribute("aria-activedescendant") ?? ""),
  };
}

test("an API command stays selected when a preceding task stops matching the query", () => {
  data.tasks = [];
  const view = render(commands());
  const api = vi.fn();
  const launch = vi.fn();
  useCommands.getState().register({ id: "tools.api.run", label: "API 컬렉션 실행", run: api });
  data.tasks = [task("a")];
  view.rerender(commands());
  useCommands.getState().register({ id: "projects.launch", label: "시작 구성 실행", run: launch });
  const { select, selected } = palette("실행");
  select("ArrowDown");
  expect(selected()).toHaveTextContent("API 컬렉션 실행");
  data.tasks = [task("a", "idle")];
  view.rerender(commands());
  select("Enter");
  expect(launch).not.toHaveBeenCalled();
  expect(api).toHaveBeenCalledOnce();
  expect(selected()).toHaveTextContent("API 컬렉션 실행");
});

test("a new task before the selected terminal action does not change what Enter runs", () => {
  data.tasks = [];
  const view = render(commands());
  const create = vi.fn();
  const popout = vi.fn();
  useCommands.getState().register({ id: "term.new", label: "새 터미널", run: create });
  useCommands.getState().register({ id: "term.popout", label: "터미널을 새 창으로", run: popout });
  const { select, selected } = palette();
  const position = ids().indexOf("term.popout");
  expect(position).toBeGreaterThan(0);
  for (let i = 0; i < position; i++) select("ArrowDown");
  expect(selected()).toHaveTextContent("터미널을 새 창으로");
  data.tasks = [task("a")];
  view.rerender(commands());
  select("Enter");
  expect(create).not.toHaveBeenCalled();
  expect(popout).toHaveBeenCalledOnce();
});

test.each(["a", "b"])("reordering keeps task %s selected until the user edits the search", (id) => {
  data.tasks = [task("a"), task("b")];
  const view = render(commands());
  const { select, selected, search } = palette("agents.open");
  if (id === "b") select("ArrowDown");
  expect(selected()).toHaveTextContent(`작업 ${id}`);
  data.tasks = [task("b", "idle"), task("a")];
  view.rerender(commands());
  expect(selected()).toHaveTextContent(`작업 ${id}`);
  select("Enter");
  expect(opened()).toBe(id);
  search("작업으로 이동");
  expect(selected()).toHaveTextContent("작업 b");
});

test.each(["idle", "closed"] as const)("a task becoming %s cannot hand Enter to a launch action", (state) => {
  data.tasks = [task("a")];
  const view = render(commands());
  const launch = vi.fn();
  useCommands.getState().register({ id: "projects.launch", label: "시작 구성 실행", run: launch });
  const { input, select, selected, close } = palette("실행");
  expect(selected()).toHaveTextContent("작업 a");
  data.tasks = [task("a", state)];
  view.rerender(commands());
  select("Enter");
  expect(launch).not.toHaveBeenCalled();
  expect(opened()).toBeUndefined();
  expect(close).not.toHaveBeenCalled();
  expect(input).not.toHaveAttribute("aria-activedescendant");
  expect(screen.queryByRole("option", { selected: true })).toBeNull();
  fireEvent.keyDown(input, { key: "ArrowDown", isComposing: true });
  select("Enter");
  expect(launch).not.toHaveBeenCalled();
  select("ArrowDown");
  expect(selected()).toHaveTextContent("시작 구성 실행");
  fireEvent.keyDown(input, { key: "Enter", keyCode: 229 });
  expect(launch).not.toHaveBeenCalled();
  select("Enter");
  expect(launch).toHaveBeenCalledOnce();
  expect(close).toHaveBeenCalledExactlyOnceWith(false);
});

test("losing all task matches does not preselect a late command until the pointer moves", () => {
  data.tasks = [task("a"), task("b")];
  const view = render(commands());
  const { input, select, selected } = palette("실행");
  select("ArrowDown");
  expect(selected()).toHaveTextContent("작업 b");
  data.tasks = [task("a")];
  view.rerender(commands());
  expect(selected()).toHaveTextContent("작업 a");
  data.tasks = [];
  view.rerender(commands());
  expect(screen.queryByRole("option")).toBeNull();
  const launch = vi.fn();
  act(() => {
    useCommands.getState().register({ id: "projects.launch", label: "시작 구성 실행", run: launch });
  });
  const option = screen.getByRole("option");
  fireEvent.mouseEnter(option);
  select("Enter");
  expect(launch).not.toHaveBeenCalled();
  expect(input).not.toHaveAttribute("aria-activedescendant");
  fireEvent.mouseMove(option);
  expect(selected()).toBe(option);
  fireEvent.keyDown(option, { key: "Enter", isComposing: true });
  expect(launch).not.toHaveBeenCalled();
  fireEvent.click(option);
  expect(launch).toHaveBeenCalledOnce();
});

describe("[중단] by its key and from the palette", () => {
  const key = (at: Element | Window = window) =>
    fireEvent.keyDown(at, { code: "KeyX", key: "X", ctrlKey: true, shiftKey: true });
  const none = "현재 칸에 중단할 답변이 없습니다";
  let take: (() => void) | undefined;
  beforeEach(() => {
    data.tasks = [];
    useToasts.setState({ items: [] });
  });
  afterEach(() => take?.());
  const offer = () => {
    const stop = vi.fn();
    take = offerStop(stop);
    return stop;
  };

  test.each([
    ["the main window", undefined],
    ["a popout, which forwards nothing", vi.fn()],
  ])("in %s", (_name, forward) => {
    render(commands(forward));
    const stop = offer();
    // Taken: neither the browser nor a shell gets it.
    expect(key()).toBe(false);
    expect(stop).toHaveBeenCalledTimes(1);
    act(() => items().get("chat.stop")!.run());
    expect(stop).toHaveBeenCalledTimes(2);
    expect(forward ?? vi.fn()).not.toHaveBeenCalled();
    expect(useToasts.getState().items).toEqual([]);
    expect(items().get("chat.stop")).toMatchObject({
      label: "답변 중단",
      keys: ["Ctrl", "Shift", "X"],
      pane: true,
    });
  });

  test("without an answer the key goes on, and the palette says so", () => {
    render(commands());
    expect(key()).toBe(true);
    expect(useToasts.getState().items).toEqual([]);
    act(() => items().get("chat.stop")!.run());
    expect(useToasts.getState().items.map(({ title }) => title)).toEqual([none]);
  });

  /** Two conversations side by side, each answering. `active`: the pane the user is in. */
  async function panes() {
    const wire = new ProjectWire();
    const running = (id: string) => conversation(id, { turn: { id: `turn-${id}`, by: "user", startedMs: 1 } });
    for (const id of ["a", "b"]) act(() => feedOf(wire.client, id).accept(running(id)));
    const info = (active: boolean) => ({ active, holdsFocus: () => false });
    const node = (active: string) => (
      <RpcProvider client={wire.client}>
        {commands()}
        {["a", "b"].map((id) => (
          <PaneContext key={id} value={info(active === id)}>
            <StatusLine task={chatTask(id)} feed={feedOf(wire.client, id)} />
          </PaneContext>
        ))}
        <textarea data-keyscope="terminal" aria-label="셸" />
      </RpcProvider>
    );
    const view = render(node("a"));
    await act(async () => {});
    return {
      wire,
      stops: () => wire.requests("agents.interrupt").map(({ params }) => (params as { what: unknown }).what),
      enter: (active: string) => view.rerender(node(active)),
    };
  }

  test("only the answer in the active pane is stopped, and a shell that is active gets the key", async () => {
    const { stops, enter } = await panes();
    enter("b");
    await act(async () => void key());
    expect(stops()).toEqual([{ type: "turn", turn: "turn-b" }]);
    enter("a");
    await act(async () => void key());
    expect(stops().at(-1)).toEqual({ type: "turn", turn: "turn-a" });
    enter("shell");
    const shell = screen.getByRole("textbox", { name: "셸" });
    shell.focus();
    const typed = vi.fn();
    shell.addEventListener("keydown", typed);
    let passed: boolean | undefined;
    await act(async () => void (passed = key(shell)));
    expect(passed).toBe(true);
    expect(typed).toHaveBeenCalledTimes(1);
    expect(stops()).toHaveLength(2);
  });

  test("a_second_press_sends_no_second_stop", async () => {
    const { stops, wire } = await panes();
    await act(async () => void key());
    await act(async () => void key());
    // It is ours while the stop is on its way.
    expect(key()).toBe(false);
    const stopping = { turn: { id: "turn-a", by: "user" as const, startedMs: 1 }, stopping: 1, interrupting: true };
    act(() => feedOf(wire.client, "a").accept(conversation("a", { head: 2, ...stopping })));
    expect(key()).toBe(true);
    await act(async () => {});
    expect(stops()).toHaveLength(1);
    expect(useToasts.getState().items).toEqual([]);
  });

  test("a shell in the panel at the bottom keeps the key", () => {
    render(
      <>
        {commands()}
        <div data-region="bottom">
          <textarea data-keyscope="terminal" aria-label="셸" />
        </div>
      </>,
    );
    const stop = offer();
    const shell = screen.getByRole("textbox", { name: "셸" });
    shell.focus();
    expect(key(shell)).toBe(true);
    expect(stop).not.toHaveBeenCalled();
  });
});

test("the shortcut targets the live request position even when another sibling was notified", () => {
  data.tasks = [
    {
      ...chatTask("a", "waiting"),
      attention: { kind: "input", atMs: 4, seq: 1, request: 21, message: "새 권한 확인" },
    },
  ];
  function Position() {
    const row = useRequested("a");
    return <output>{row?.position}</output>;
  }
  render(
    <>
      {commands()}
      <Position />
    </>,
  );
  fireEvent.keyDown(window, { code: "KeyJ", ctrlKey: true, shiftKey: true });
  expect(screen.getByText("21")).toBeInTheDocument();
  act(() => resetWorkbench());
});
