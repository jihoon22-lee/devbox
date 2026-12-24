import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { RpcProvider } from "../../rpc/RpcProvider";
import { useCurrentProject } from "../projects/store";
import { ProjectWire } from "../projects/test-wire";
import { BottomLogs } from "./BottomLogs";
import { usePinnedLogSources } from "./pinnedSources";
import { runFixture } from "./test-wire";

beforeEach(() => {
  useCurrentProject.setState({ id: "p", unlinked: false });
  usePinnedLogSources.setState({ byOwner: {} });
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(320);
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(900);
});
function setup() {
  const wire = new ProjectWire();
  const view = render(
    <RpcProvider client={wire.client}>
      <BottomLogs />
    </RpcProvider>,
  );
  return { wire, view };
}
async function replyRecent(wire: ProjectWire, id = "run-1") {
  await waitFor(() => expect(wire.requests("runtime.runs").length).toBeGreaterThan(0));
  await act(async () => wire.reply("runtime.runs", { rev: "1", items: [{ ...runFixture, id }] }));
  await waitFor(() => expect(wire.requests("logs.open").length).toBeGreaterThan(0));
}

test("shows the current project's latest run, and pins the edited sources", async () => {
  const { wire } = setup();
  await replyRecent(wire);
  expect(wire.request("runtime.runs").params).toEqual({ projectId: "p", limit: 1 });
  expect(wire.request("logs.open").params).toMatchObject({ sources: [{ kind: "run", runId: "run-1" }] });
  await act(async () => wire.reply("logs.open", { streamId: 7 }));
  fireEvent.click(screen.getByRole("button", { name: "로그 도구" }));
  fireEvent.click(screen.getByRole("button", { name: "소스 추가" }));
  fireEvent.change(screen.getByLabelText("소스 종류"), { target: { value: "file" } });
  fireEvent.change(screen.getByLabelText("소스 경로 또는 ID"), { target: { value: "/owned/test.log" } });
  fireEvent.click(screen.getByRole("button", { name: "추가" }));
  fireEvent.click(screen.getByRole("button", { name: "하단 로그에 고정" }));
  expect(usePinnedLogSources.getState().byOwner["project:p"]).toEqual([
    { kind: "run", runId: "run-1" },
    { kind: "file", path: "/owned/test.log" },
  ]);
  fireEvent.click(screen.getByRole("button", { name: "로그 도구" }));
  expect(screen.getByRole("button", { name: "고정 해제" })).toBeInTheDocument();
});

test("project changes close old streams, isolate pins, and closing the panel disposes the current stream", async () => {
  usePinnedLogSources.getState().set("project:p", [{ kind: "file", path: "/p.log" }]);
  usePinnedLogSources.getState().set("project:q", [{ kind: "container", id: "q-container" }]);
  const { wire, view } = setup();
  await waitFor(() => expect(wire.requests("logs.open")).toHaveLength(1));
  expect(wire.requests("runtime.runs")).toHaveLength(0);
  await act(async () => wire.reply("logs.open", { streamId: 7 }));
  act(() => useCurrentProject.setState({ id: "q" }));
  await waitFor(() => expect(wire.requests("logs.open")).toHaveLength(2));
  expect(wire.sent.filter((m) => m.type === "streamClose" && m.stream === 7)).toHaveLength(1);
  expect(wire.request("logs.open", -1).params).toMatchObject({ sources: [{ kind: "container", id: "q-container" }] });
  await act(async () => wire.reply("logs.open", { streamId: 8 }));
  view.rerender(
    <RpcProvider client={wire.client}>
      <div />
    </RpcProvider>,
  );
  expect(wire.sent.filter((m) => m.type === "streamClose" && m.stream === 8)).toHaveLength(1);
});

test("unpin restores latest-run fallback and retains the other project's pins", async () => {
  usePinnedLogSources.getState().set("project:p", [{ kind: "file", path: "/p.log" }]);
  usePinnedLogSources.getState().set("project:q", [{ kind: "run", runId: "q" }]);
  const { wire } = setup();
  fireEvent.click(screen.getByRole("button", { name: "로그 도구" }));
  fireEvent.click(screen.getByRole("button", { name: "고정 해제" }));
  await replyRecent(wire);
  expect(usePinnedLogSources.getState().byOwner["project:p"]).toBeUndefined();
  expect(usePinnedLogSources.getState().byOwner["project:q"]).toEqual([{ kind: "run", runId: "q" }]);
  fireEvent.click(await screen.findByRole("button", { name: "로그 도구" }));
  expect(await screen.findByText("run:run-1")).toBeInTheDocument();
});

test("latest-run errors retry and an empty project allows adding a source", async () => {
  const { wire } = setup();
  await waitFor(() => expect(wire.requests("runtime.runs")).toHaveLength(1));
  await act(async () => wire.fail("runtime.runs"));
  expect(await screen.findByRole("alert")).toHaveTextContent("최근 실행을 불러오지 못했습니다");
  fireEvent.click(screen.getByRole("button", { name: "다시 시도" }));
  await waitFor(() => expect(wire.requests("runtime.runs")).toHaveLength(2));
  await act(async () => wire.reply("runtime.runs", { rev: "1", items: [] }));
  fireEvent.click(await screen.findByRole("button", { name: "로그 도구" }));
  expect(screen.getByRole("button", { name: "소스 추가" })).toBeInTheDocument();
  expect(wire.requests("logs.open")).toHaveLength(0);
});

test("전체 without a pin asks every project's latest run, and an empty answer opens nothing", async () => {
  useCurrentProject.setState({ id: undefined });
  const { wire } = setup();
  await waitFor(() => expect(wire.requests("runtime.runs")).toHaveLength(1));
  expect(wire.request("runtime.runs").params).toEqual({ projectId: null, limit: 1 });
  await act(async () => wire.reply("runtime.runs", { rev: "1", items: [] }));
  expect(await screen.findByText("로그 소스를 추가해 주세요.")).toBeInTheDocument();
  expect(wire.requests("logs.open")).toHaveLength(0);
});

const scopes = [
  ["전체", { id: undefined, unlinked: false }, "personal"],
  ["미연결", { id: undefined, unlinked: true }, "personal"],
  ["프로젝트", { id: "p", unlinked: false }, "project:p"],
] as const;

test.each(scopes)("%s with a pin opens it and asks no latest run", async (_, scope, owner) => {
  useCurrentProject.setState(scope);
  usePinnedLogSources.getState().set("personal", [{ kind: "file", path: "/me.log" }]);
  usePinnedLogSources.getState().set("project:p", [{ kind: "file", path: "/p.log" }]);
  const { wire } = setup();
  await waitFor(() => expect(wire.requests("logs.open")).toHaveLength(1));
  expect(wire.request("logs.open").params).toMatchObject({
    sources: [{ kind: "file", path: owner === "personal" ? "/me.log" : "/p.log" }],
  });
  expect(wire.requests("runtime.runs")).toHaveLength(0);
  fireEvent.click(screen.getByRole("button", { name: "로그 도구" }));
  fireEvent.click(screen.getByRole("button", { name: "고정 해제" }));
  expect(Object.keys(usePinnedLogSources.getState().byOwner)).toEqual([
    owner === "personal" ? "project:p" : "personal",
  ]);
});

test.each(scopes)("%s without a pin", async (name, scope) => {
  useCurrentProject.setState(scope);
  const { wire } = setup();
  await replyRecent(wire);
  expect(wire.requests("runtime.runs")).toHaveLength(1);
  // Unlinked work has the latest personal run.
  expect(wire.request("runtime.runs").params).toEqual(
    name === "미연결"
      ? { owner: { kind: "personal" }, projectId: null, limit: 1 }
      : { projectId: scope.id ?? null, limit: 1 },
  );
  expect(wire.request("logs.open").params).toMatchObject({ sources: [{ kind: "run", runId: "run-1" }] });
});

test("전체 with no project adds a file source and pins it to personal", async () => {
  useCurrentProject.setState({ id: undefined });
  const { wire } = setup();
  await waitFor(() => expect(wire.requests("runtime.runs")).toHaveLength(1));
  await act(async () => wire.reply("runtime.runs", { rev: "1", items: [] }));
  fireEvent.click(await screen.findByRole("button", { name: "로그 도구" }));
  fireEvent.click(screen.getByRole("button", { name: "소스 추가" }));
  fireEvent.change(screen.getByLabelText("소스 종류"), { target: { value: "file" } });
  fireEvent.change(screen.getByLabelText("소스 경로 또는 ID"), { target: { value: "/var/log/x.log" } });
  fireEvent.click(screen.getByRole("button", { name: "추가" }));
  fireEvent.click(screen.getByRole("button", { name: "하단 로그에 고정" }));
  expect(usePinnedLogSources.getState().byOwner).toEqual({ personal: [{ kind: "file", path: "/var/log/x.log" }] });
});

test.each([
  ["devbox", "a late first answer"],
  ["vscode", "a rejected place"],
])("lines of a run, a container and a file each ask with their own source (%s)", async (editor) => {
  const onOpenCode = vi.fn();
  usePinnedLogSources.getState().set("project:p", [
    { kind: "run", runId: "a" },
    { kind: "container", id: "b" },
    { kind: "file", path: "/c.log" },
  ]);
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <BottomLogs onOpenCode={onOpenCode} />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("logs.open")).toHaveLength(1));
  await act(async () => wire.reply("logs.open", { streamId: 7 }));
  fireEvent.click(screen.getByRole("button", { name: "로그 도구" }));
  fireEvent.change(screen.getByLabelText("파일 위치 열기"), { target: { value: editor } });
  fireEvent.click(screen.getByRole("button", { name: "로그 도구" }));
  const sources = [
    { kind: "run", runId: "a" },
    { kind: "container", id: "b" },
    { kind: "file", path: "/c.log" },
  ];
  const { streamFrame } = await import("../../rpc/frame");
  act(() => {
    const text = sources
      .map((src, i) =>
        JSON.stringify({ src, ts: `2026-10-20T00:00:0${i}Z`, stream: "stdout", text: `at src/f${i}.ts:1:1` }),
      )
      .join("\n");
    for (const cb of wire.frames) cb(streamFrame(7, 0, new TextEncoder().encode(`${text}\n`)));
  });
  for (let i = 0; i < 3; i++) fireEvent.click(await screen.findByRole("button", { name: `src/f${i}.ts:1:1` }));
  await waitFor(() => expect(wire.requests("observe.resolve_location")).toHaveLength(3));
  const asked = wire.requests("observe.resolve_location").map((item) => item.params as Record<string, unknown>);
  expect(asked.map((params) => params.source)).toEqual(sources);
  expect(asked.every((params) => !("projectId" in params))).toBe(true);
  const [first, , last] = wire.requests("observe.resolve_location");
  const answer = (request: (typeof wire.sent)[number] | undefined, result: object) =>
    act(async () => wire.deliver({ type: "response", id: request!.id, ...result }));
  if (editor === "vscode") {
    await answer(last, { error: { code: "observe.source_without_project" } });
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "파일 위치를 열지 못했습니다. 이 컨테이너가 어느 프로젝트의 것인지 알 수 없습니다.",
    );
    return;
  }
  await answer(last, { result: { path: "/fixture/p/src/f2.ts", line: 1, column: 1 } });
  await waitFor(() => expect(wire.requests("projects.list")).toHaveLength(1));
  await act(async () =>
    wire.reply("projects.list", {
      rev: "1",
      items: [{ id: "p", name: "app", path: "/fixture/p", favorite: false, addedMs: 1 }],
    }),
  );
  await waitFor(() => expect(wire.requests("files.stat")).toHaveLength(1));
  await act(async () =>
    wire.reply("files.stat", { kind: "file", key: { root: "project:p", path: "src/f2.ts" }, size: 1, rev: "1" }),
  );
  await waitFor(() => expect(onOpenCode).toHaveBeenCalledTimes(1));
  await answer(first, { result: { path: "/fixture/p/src/f0.ts", line: 1, column: 1 } });
  await waitFor(() => expect(wire.requests("projects.list")).toHaveLength(2));
  await act(async () =>
    wire.reply("projects.list", {
      rev: "1",
      items: [{ id: "p", name: "app", path: "/fixture/p", favorite: false, addedMs: 1 }],
    }),
  );
  await waitFor(() => expect(wire.requests("files.stat")).toHaveLength(2));
  await act(async () =>
    wire.reply("files.stat", { kind: "file", key: { root: "project:p", path: "src/f0.ts" }, size: 1, rev: "1" }),
  );
  expect(onOpenCode).toHaveBeenCalledExactlyOnceWith({ root: "project:p", path: "src/f2.ts" }, { line: 1, column: 1 });
});

test("late stream-open responses after project changes are closed and pinned failures remain retryable", async () => {
  usePinnedLogSources.getState().set("project:p", [{ kind: "file", path: "/p.log" }]);
  usePinnedLogSources.getState().set("project:q", [{ kind: "file", path: "/q.log" }]);
  const { wire } = setup();
  await waitFor(() => expect(wire.requests("logs.open")).toHaveLength(1));
  const old = wire.request("logs.open");
  act(() => useCurrentProject.setState({ id: "q" }));
  await waitFor(() => expect(wire.requests("logs.open")).toHaveLength(2));
  await act(async () => wire.deliver({ type: "response", id: old.id, result: { streamId: 70 } }));
  expect(wire.sent.filter((m) => m.type === "streamClose" && m.stream === 70)).toHaveLength(1);
  await act(async () => wire.fail("logs.open"));
  expect(await screen.findByRole("alert")).toHaveTextContent("로그를 열지 못했습니다");
  expect(usePinnedLogSources.getState().byOwner["project:q"]).toEqual([{ kind: "file", path: "/q.log" }]);
  fireEvent.click(screen.getByRole("button", { name: "다시 연결" }));
  await waitFor(() => expect(wire.requests("logs.open")).toHaveLength(3));
  expect(wire.request("logs.open", -1).params).toMatchObject({ sources: [{ kind: "file", path: "/q.log" }] });
});

test("runtime changes replace the recent fallback and close the previous stream", async () => {
  const { wire } = setup();
  await replyRecent(wire);
  await act(async () => wire.reply("logs.open", { streamId: 7 }));
  const subscription = wire.sent.find(
    (message) => message.type === "subscribe" && message.topic === "runtime.changed",
  )!;
  await act(async () =>
    wire.deliver({ type: "event", subId: subscription.id, rev: "2", payload: { rev: "2", projectId: "p" } }),
  );
  await waitFor(() => expect(wire.requests("runtime.runs")).toHaveLength(2));
  await act(async () => wire.reply("runtime.runs", { rev: "2", items: [{ ...runFixture, id: "new-run" }] }));
  await waitFor(() => expect(wire.requests("logs.open")).toHaveLength(2));
  expect(wire.sent.filter((m) => m.type === "streamClose" && m.stream === 7)).toHaveLength(1);
  expect(wire.request("logs.open", -1).params).toMatchObject({ sources: [{ kind: "run", runId: "new-run" }] });
});

test("bottom logs opens file locations in Devbox code editor when onOpenCode is provided", async () => {
  const wire = new ProjectWire();
  const onOpenCode = vi.fn();
  render(
    <RpcProvider client={wire.client}>
      <BottomLogs onOpenCode={onOpenCode} />
    </RpcProvider>,
  );
  await replyRecent(wire);
  await act(async () => wire.reply("logs.open", { streamId: 7 }));
  fireEvent.click(screen.getByRole("button", { name: "로그 도구" }));
  expect(screen.getByLabelText("파일 위치 열기")).toHaveValue("devbox");
  fireEvent.click(screen.getByRole("button", { name: "로그 도구" }));
  const { streamFrame } = await import("../../rpc/frame");
  act(() => {
    const bytes = new TextEncoder().encode(
      `${JSON.stringify({ src: { kind: "run", runId: "run-1" }, ts: "2026-10-20T00:00:00Z", stream: "stderr", text: "error src/main.ts:14:2" })}\n`,
    );
    for (const cb of wire.frames) cb(streamFrame(7, 0, bytes));
  });
  fireEvent.click(await screen.findByRole("button", { name: "src/main.ts:14:2" }));
  await waitFor(() => expect(wire.requests("observe.resolve_location")).toHaveLength(1));
  await act(async () =>
    wire.reply("observe.resolve_location", { path: "/fixture/p/src/main.ts", line: 14, column: 2 }),
  );
  await waitFor(() => expect(wire.requests("projects.list")).toHaveLength(1));
  await act(async () =>
    wire.reply("projects.list", {
      rev: "1",
      items: [{ id: "p", name: "app", path: "/fixture/p", favorite: false, addedMs: 1 }],
    }),
  );
  await waitFor(() => expect(wire.requests("files.stat")).toHaveLength(1));
  await act(async () =>
    wire.reply("files.stat", { kind: "file", key: { root: "project:p", path: "src/main.ts" }, size: 10, rev: "1" }),
  );
  await waitFor(() =>
    expect(onOpenCode).toHaveBeenCalledWith({ root: "project:p", path: "src/main.ts" }, { line: 14, column: 2 }),
  );
});
