import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { type ComponentProps, StrictMode } from "react";
import { CommandPalette } from "../../shell/CommandPalette";
import { useCommands } from "../../shell/commands";
import { AgentCommands } from "./AgentCommands";
import type { AgentTask, ToolProfile } from "./model";
import * as model from "./model";
import { profiles, task } from "./test-fixtures";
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
const commands = (navigate = vi.fn(), forward?: ComponentProps<typeof AgentCommands>["forward"]) => (
  <AgentCommands navigate={navigate} currentId={() => undefined} forward={forward} />
);

beforeEach(() => {
  data.profiles.data = { items: profiles.slice(0, 1) };
});
afterEach(() => {
  cleanup();
  useAgentsUi.getState().setCreating(false);
  useCommands.setState({ items: new Map() });
});

test("a popout forwards only global commands and shortcuts to the latest handler until unmount", () => {
  data.tasks = [task("a", "waiting")];
  const navigate = vi.fn();
  const first = vi.fn();
  const second = vi.fn();
  const view = render(commands(navigate, first));
  const globals = ["agents.new", "agents.nextWaiting"];
  const shortcuts = () => {
    for (const code of ["KeyN", "KeyJ"]) fireEvent.keyDown(window, { code, ctrlKey: true, shiftKey: true });
  };
  for (const forward of [first, second]) {
    view.rerender(commands(navigate, forward));
    expect(ids()).toEqual(globals);
    for (const id of globals) act(() => items().get(id)!.run());
    shortcuts();
    const sent = [{ newAgent: null }, "agents.nextWaiting"];
    expect(forward.mock.calls).toEqual([...sent, ...sent].map((request) => [request]));
  }
  view.unmount();
  expect(ids()).toEqual([]);
  shortcuts();
  expect(first).toHaveBeenCalledTimes(4);
  expect(second).toHaveBeenCalledTimes(4);
  expect(navigate).not.toHaveBeenCalled();
  expect(useAgentsUi.getState().creating).toBe(false);
});

test("switching to a popout removes task commands atomically and returning restores current local actions", () => {
  data.tasks = [task("a"), task("b")];
  const navigate = vi.fn();
  const forward = vi.fn();
  const view = render(commands(navigate));
  const published: string[][] = [];
  const off = useCommands.subscribe(() => published.push(ids()));
  try {
    view.rerender(commands(navigate, forward));
    const globals = ["agents.new", "agents.nextWaiting"];
    expect(published).toEqual([globals]);
    data.tasks = [{ ...task("a", "waiting"), title: "변경", profile: "codex" }, task("b", "closed")];
    data.profiles.data = { items: profiles };
    view.rerender(commands(navigate, forward));
    expect(published).toEqual([globals]);
    view.rerender(commands(navigate));
    expect(published).toEqual([globals, [...globals, "agents.open.a"]]);
    expect(items().get("agents.open.a")?.label).toBe("작업으로 이동: 변경 · Codex · 입력 대기");
    items().get("agents.open.a")!.run();
    fireEvent.keyDown(window, { code: "KeyJ", ctrlKey: true, shiftKey: true });
    act(() => items().get("agents.new")!.run());
    expect(navigate.mock.calls).toEqual([["a"], ["a"], []]);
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
    const navigate = vi.fn();
    data.tasks = [task("0", "running", 2), ...data.tasks.slice(1)];
    view.rerender(commands(navigate));
    expect(published).toHaveLength(1);
    expect(published[0]).toBe(count + 32);
    expect(before.get("agents.open.0")?.label).toContain("다음 지시 대기");
    expect(items().get("agents.open.0")?.label).toContain("실행 중");
    for (const [id, command] of before) {
      if (id !== "agents.open.0") expect(items().get(id)).toBe(command);
    }
    items().get("agents.open.0")?.run();
    items().get("agents.open.1")?.run();
    expect(navigate.mock.calls).toEqual([["0"], ["1"]]);
    view.unmount();
    expect(published).toEqual([count + 32, 30]);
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
    const navigate = vi.fn();
    data.tasks = [task("a", "running", 2), task("c", "closed")];
    view.rerender(commands(navigate));
    expect(published).not.toHaveBeenCalled();
    expect(items()).toBe(before);
    before.get("agents.open.a")?.run();
    expect(navigate).toHaveBeenCalledExactlyOnceWith("a");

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
  const navigate = vi.fn();
  data.tasks = [task("c"), task("b", "closed"), task("a"), task("d")];
  view.rerender(commands(navigate));
  expect(ids()).toEqual([
    "before",
    "agents.new",
    "agents.nextWaiting",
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
  expect(navigate).toHaveBeenCalledExactlyOnceWith("a");
});

test("StrictMode keeps the last duplicate and never replaces or removes a newer owner", () => {
  data.tasks = [task("a"), task("b"), task("a", "idle")];
  const view = render(<StrictMode>{commands()}</StrictMode>);
  expect(ids()).toEqual(["agents.new", "agents.nextWaiting", "agents.open.a", "agents.open.b"]);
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
  for (let i = 0; i < 3; i++) select("ArrowDown");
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
  const navigate = vi.fn();
  data.tasks = [task("b", "idle"), task("a")];
  view.rerender(commands(navigate));
  expect(selected()).toHaveTextContent(`작업 ${id}`);
  select("Enter");
  expect(navigate).toHaveBeenCalledExactlyOnceWith(id);
  search("작업으로 이동");
  expect(selected()).toHaveTextContent("작업 b");
});

test.each(["idle", "closed"] as const)("a task becoming %s cannot hand Enter to a launch action", (state) => {
  const navigate = vi.fn();
  data.tasks = [task("a")];
  const view = render(commands(navigate));
  const launch = vi.fn();
  useCommands.getState().register({ id: "projects.launch", label: "시작 구성 실행", run: launch });
  const { input, select, selected, close } = palette("실행");
  expect(selected()).toHaveTextContent("작업 a");
  data.tasks = [task("a", state)];
  view.rerender(commands(navigate));
  select("Enter");
  expect(launch).not.toHaveBeenCalled();
  expect(navigate).not.toHaveBeenCalled();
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
  const navigate = vi.fn();
  data.tasks = [task("a"), task("b")];
  const view = render(commands(navigate));
  const { input, select, selected } = palette("실행");
  select("ArrowDown");
  expect(selected()).toHaveTextContent("작업 b");
  data.tasks = [task("a")];
  view.rerender(commands(navigate));
  expect(selected()).toHaveTextContent("작업 a");
  data.tasks = [];
  view.rerender(commands(navigate));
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
