/** What stays in the tools pane while its tab is hidden, and what ends. */
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, beforeEach, expect, it } from "vitest";
import { useToasts } from "../../ui";
import { goSection } from "../../workbench/history";
import { activePane } from "../../workbench/layout";
import { applyLink, readLink } from "../../workbench/links";
import { closeTargets, openTarget } from "../../workbench/open";
import { useWorkbench } from "../../workbench/store";
import { useCurrentProject } from "../projects/store";
import { ProjectWire } from "../projects/test-wire";
import { emptyDraft } from "./api/model/draft";
import { fileFromDraft } from "./api/model/fileDraft";
import { useApiTabs } from "./api/store";
import { FakeBackend, textResponse } from "./api/test-backend";
import { bumpCollections } from "./api/useCollections";
import type { ToolsSearch } from "./search";
import { ToolsCommands } from "./ToolsCommands";
import { renderTools, resetTools, showTools } from "./test-tools";
import { hasToolInput } from "./transforms/frame/toolState";
import { sendToTransforms, useTransformHandoff } from "./transforms/handoff";

const personal = { kind: "personal" } as const;
// The converters are loaded lazily; the first load may take longer than a query waits.
beforeAll(() => import("./transforms/TransformsPage"), 60_000);
beforeEach(() => {
  resetTools();
  useToasts.setState({ items: [] });
});
afterEach(() => {
  cleanup();
  useApiTabs.getState().reset();
  useCurrentProject.setState({ id: undefined });
});

async function setup(search: ToolsSearch, backend = new FakeBackend(), wire = new ProjectWire()) {
  renderTools({ backend, client: wire.client });
  await screen.findByRole("heading", { name: "API 컬렉션" });
  showTools(search);
  return { backend, wire, user: userEvent.setup() };
}
/** Another tab comes in front, so the tools pane is not drawn. */
const hide = () => act(() => void openTarget({ kind: "empty", id: "away" }));
const back = () => act(() => void openTarget({ kind: "page", name: "tools" }));
const body = () => screen.getByRole("region", { name: "본문" });
const deferred = <T,>() => {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => {
    resolve = done;
  });
  return { promise, resolve };
};
const LEFT = "화면을 떠나 연결을 닫았습니다. 다른 화면과 함께 보려면 칸을 나누세요.";

it("keeps what was typed into a converter and its output until another converter is chosen", async () => {
  const stored = () => JSON.stringify({ ...localStorage });
  await setup({ view: "transforms", tool: "json-format" });
  const input = () => screen.getByRole("textbox", { name: "입력" });
  fireEvent.change(await screen.findByRole("textbox", { name: "입력" }), { target: { value: '{"kept":"private"}' } });
  await waitFor(() => expect(screen.getByRole("region", { name: "출력" })).toHaveTextContent('"kept": "private"'));
  expect(hasToolInput()).toBe(true);
  hide();
  expect(screen.queryByRole("textbox", { name: "입력" })).toBeNull();
  expect(hasToolInput()).toBe(true);
  back();
  expect(input()).toHaveValue('{"kept":"private"}');
  await waitFor(() => expect(screen.getByRole("region", { name: "출력" })).toHaveTextContent('"kept": "private"'));
  expect(stored()).not.toContain("private");
  const picker = () => screen.getByRole("combobox", { name: "변환 도구" });
  fireEvent.change(picker(), { target: { value: "case" } });
  expect(input()).toHaveValue("");
  fireEvent.change(picker(), { target: { value: "json-format" } });
  expect(input()).toHaveValue("");
  expect(hasToolInput()).toBe(false);
});

it("keeps a made result, and forgets everything when the pane closes", async () => {
  const { user } = await setup({ view: "transforms", tool: "lorem" });
  await user.click(await screen.findByRole("button", { name: "생성" }));
  const output = () => screen.getByRole("region", { name: "Lorem 출력" }).textContent;
  const made = output();
  expect(made).toContain("Lorem");
  hide();
  back();
  expect(output()).toBe(made);
  await act(async () => void (await closeTargets(["page:tools"])));
  expect(hasToolInput()).toBe(false);
  back();
  await screen.findByRole("button", { name: "생성" });
  expect(output()).not.toBe(made);
});

it("sends a request once, and its answer is there after the tab was hidden", async () => {
  const backend = new FakeBackend();
  const answer = deferred<ReturnType<typeof textResponse>>();
  backend.reply = () => answer.promise;
  act(() => useApiTabs.getState().openNew(personal));
  const { user } = await setup({ view: "api" }, backend);
  await user.type(await screen.findByRole("textbox", { name: "URL" }), "https://fixture.invalid/");
  await user.click(screen.getByRole("button", { name: "보내기" }));
  hide();
  await act(async () => answer.resolve(textResponse("{}")));
  back();
  expect(screen.getByText("200 OK")).toBeVisible();
  expect(backend.send).toHaveBeenCalledOnce();
});

it("keeps the chosen settings tab of each request", async () => {
  let first = "";
  let second = "";
  act(() => {
    first = useApiTabs.getState().openNew(personal);
    second = useApiTabs.getState().openNew(personal);
  });
  const { user } = await setup({ view: "api" });
  await screen.findByRole("tablist", { name: "요청 설정" });
  const settings = () => within(screen.getByRole("tablist", { name: "요청 설정" }));
  const chosen = () => settings().getByRole("tab", { selected: true }).textContent;
  await user.click(settings().getByRole("tab", { name: "인증" }));
  act(() => useApiTabs.getState().select(first));
  expect(chosen()).toBe("쿼리");
  await user.click(settings().getByRole("tab", { name: "헤더" }));
  hide();
  back();
  expect(chosen()).toBe("헤더");
  act(() => useApiTabs.getState().select(second));
  expect(chosen()).toBe("인증");
});

it("closes a WebSocket when the tab is hidden and keeps what was typed and received", async () => {
  const { backend, user } = await setup({ view: "api", tool: "websocket" });
  await user.type(await screen.findByRole("textbox", { name: "URL" }), "wss://fixture.invalid/");
  await user.click(screen.getByRole("button", { name: "연결 열기" }));
  await waitFor(() => expect(backend.realtime).toHaveLength(1));
  const session = backend.realtime[0]!;
  act(() => {
    session.emit({ type: "open", protocol: null });
    session.emit({
      type: "message",
      direction: "received",
      kind: "text",
      data: "owned-message",
      dataBase64: null,
      atMs: 1,
    });
  });
  await user.type(screen.getByRole("textbox", { name: "보낼 메시지" }), "draft-message");
  act(() => {
    useCurrentProject.setState({ id: "p" });
    goSection("/runs");
  });
  expect(session.closed).toBe(false);
  hide();
  expect(session.closed).toBe(true);
  back();
  expect(screen.getByRole("status", { name: "연결 상태" })).toHaveTextContent("닫힘");
  expect(screen.getByRole("button", { name: "연결 열기" })).toBeEnabled();
  expect(screen.getByRole("textbox", { name: "URL" })).toHaveValue("wss://fixture.invalid/");
  expect(screen.getByRole("textbox", { name: "보낼 메시지" })).toHaveValue("draft-message");
  expect(screen.getByRole("status", { name: "WebSocket 메시지 개수" })).toHaveTextContent("1개");
  expect(screen.getByText(LEFT)).toBeVisible();
  expect(backend.openWs).toHaveBeenCalledOnce();
  await user.click(screen.getByRole("button", { name: "연결 열기" }));
  expect(screen.queryByText(LEFT)).toBeNull();
});

it("keeps what an MCP connection listed and marks a waiting call as cancelled", async () => {
  const { backend, user } = await setup({ view: "api", tool: "mcp" });
  await user.selectOptions(await screen.findByRole("combobox", { name: "연결 방식" }), "http");
  await user.type(screen.getByRole("textbox", { name: "MCP 주소" }), "https://fixture.invalid/mcp");
  await user.click(screen.getByRole("button", { name: "연결 열기" }));
  await waitFor(() => expect(backend.mcp).toHaveLength(1));
  const session = backend.mcp[0]!;
  await act(async () =>
    session.emit({
      type: "ready",
      serverName: "srv",
      serverVersion: "1",
      protocolVersion: "2025",
      capabilitiesJson: "{}",
    }),
  );
  await waitFor(() => expect(session.sent).toHaveLength(1));
  act(() => session.emit({ type: "result", id: session.sent[0]!.id, json: '{"tools":[{"name":"owned-tool"}]}' }));
  await user.click(screen.getByRole("option", { name: /owned-tool/ }));
  await user.click(screen.getByRole("button", { name: "도구 호출" }));
  act(() => session.emit({ type: "result", id: session.sent[1]!.id, json: '{"answer":"earlier"}' }));
  await user.click(screen.getByRole("button", { name: "도구 호출" }));
  hide();
  expect(session.closed).toBe(true);
  back();
  const results = screen.getByRole("region", { name: "MCP 결과" });
  expect(results).toHaveTextContent("earlier");
  expect(results).toHaveTextContent("취소");
  expect(results).not.toHaveTextContent("오류");
  expect(screen.getByRole("option", { name: /owned-tool/ })).toHaveAttribute("aria-selected", "true");
  for (const name of ["도구 호출", "새로고침"]) expect(screen.getByRole("button", { name })).toBeDisabled();
  expect(screen.getByRole("button", { name: "연결 열기" })).toBeEnabled();
  expect(screen.getByText(LEFT)).toBeVisible();
  expect(backend.openMcp).toHaveBeenCalledOnce();
});

it("records a running gRPC call as cancelled and a new answer does not touch it", async () => {
  const backend = new FakeBackend();
  backend.grpcCatalog = {
    source: "reflection",
    services: [
      {
        name: "demo.Echo",
        methods: [
          {
            name: "Say",
            fullName: "demo.Echo/Say",
            clientStreaming: false,
            serverStreaming: false,
            inputDefault: "{}",
          },
        ],
      },
    ],
  };
  const { user } = await setup({ view: "api", tool: "grpc" }, backend);
  await user.type(await screen.findByRole("textbox", { name: "gRPC 대상" }), "http://127.0.0.1:9");
  await user.click(screen.getByRole("button", { name: "서비스 불러오기" }));
  await screen.findByRole("option", { name: /demo\.Echo\/Say/ });
  await user.click(screen.getByRole("button", { name: "호출" }));
  await waitFor(() => expect(backend.grpcCalls).toHaveLength(1));
  hide();
  expect(backend.grpcCalls[0]!.closed).toBe(true);
  back();
  const entries = () => within(screen.getByRole("list", { name: "호출 기록" })).getAllByRole("listitem");
  expect(entries().map((item) => item.textContent)).toEqual(["demo.Echo/Say · 취소"]);
  expect(screen.getByText(LEFT)).toBeVisible();
  await user.click(screen.getByRole("button", { name: "호출" }));
  await waitFor(() => expect(backend.grpcCalls).toHaveLength(2));
  act(() => backend.grpcCalls[1]!.emit({ type: "trailers", code: 0, message: "", metadata: [] }));
  expect(entries()).toHaveLength(2);
  expect(entries()[1]).toHaveTextContent("취소");
  expect(entries()[0]).not.toHaveTextContent("취소");
  expect(backend.grpcDescribe).toHaveBeenCalledOnce();
});

it("stops a collection run when the tab is hidden and keeps the finished step", async () => {
  const backend = new FakeBackend();
  for (const name of ["1 one", "2 two", "3 three"]) {
    const draft = { ...emptyDraft(), url: "https://fixture.invalid/" };
    backend.seed(personal, `${name}.request.json`, JSON.stringify(fileFromDraft(draft, name)));
  }
  const { user } = await setup({ view: "api", tool: "runner", root: "personal" }, backend);
  await within(body()).findByRole("listitem", { name: "1. 1 one" });
  await user.click(screen.getByRole("button", { name: "3 three 위로" }));
  fireEvent.change(screen.getByRole("spinbutton", { name: "요청 사이 대기(ms)" }), { target: { value: "5000" } });
  await user.click(within(body()).getByRole("button", { name: "실행" }));
  await screen.findByRole("row", { name: "1 one" });
  hide();
  back();
  await within(body()).findByRole("listitem", { name: "1. 1 one" });
  expect(within(body()).getByRole("listitem", { name: "2. 3 three" })).toBeVisible();
  const table = screen.getByRole("table", { name: "실행 결과" });
  expect(within(table).getAllByRole("row")).toHaveLength(2);
  expect(screen.getByText("화면을 떠나 실행을 멈췄습니다. 다른 화면과 함께 보려면 칸을 나누세요.")).toBeVisible();
  expect(within(body()).getByRole("button", { name: "실행" })).toBeEnabled();
  expect(backend.send).toHaveBeenCalledOnce();
});

it("keeps the webhook drafts, and lists a listener that started while the tab was hidden", async () => {
  const wire = new ProjectWire();
  const { user } = await setup({ view: "webhooks" }, new FakeBackend(), wire);
  const listeners = (items: unknown[]) => act(async () => wire.reply("webhooks.listeners", { items }));
  const one = { id: "one", port: 8081, lan: false, running: true, addresses: [] };
  await waitFor(() => expect(wire.requests("webhooks.listeners")).toHaveLength(1));
  await listeners([one]);
  await user.clear(screen.getByRole("spinbutton", { name: "포트" }));
  await user.type(screen.getByRole("spinbutton", { name: "포트" }), "9000");
  await user.type(await screen.findByRole("textbox", { name: "응답 본문" }), "rule-draft");
  await user.click(screen.getByRole("button", { name: "수신 시작" }));
  hide();
  await act(async () => wire.reply("webhooks.start", { ...one, id: "two", port: 9000 }));
  await waitFor(() => expect(wire.requests("webhooks.listeners").length).toBeGreaterThan(1));
  await listeners([one, { ...one, id: "two", port: 9000 }]);
  back();
  expect(screen.getByRole("spinbutton", { name: "포트" })).toHaveValue(9000);
  expect(await screen.findByRole("option", { name: /9000/ })).toBeInTheDocument();
  expect(screen.getByRole("combobox", { name: "리스너" })).toHaveValue("two");
  expect(wire.requests("webhooks.start")).toHaveLength(1);
});

it("opens a tools tab with the sent selection and puts the focus there", async () => {
  await setup({ view: "api" });
  render(<ToolsCommands />);
  hide();
  await act(async () => sendToTransforms('{"from":"shell"}', "terminal"));
  expect(await screen.findByRole("textbox", { name: "입력" })).toHaveValue('{"from":"shell"}');
  await waitFor(() =>
    expect(document.activeElement?.closest("[data-pane-target]")).toHaveAttribute("data-pane-target", "page:tools"),
  );
});

it("drops the sent text and says so when no tab can be opened", async () => {
  await setup({ view: "api" });
  render(<ToolsCommands />);
  await act(async () => void (await closeTargets(["page:tools"])));
  act(() => {
    for (let index = 0; index < 64; index++) openTarget({ kind: "terminal", id: `full-${index}` });
  });
  await act(async () => sendToTransforms('{"private":1}', "terminal"));
  expect(useTransformHandoff.getState().pending).toBeNull();
  expect(useToasts.getState().items.map((item) => item.title)).toContain("변환 도구를 열지 못했습니다.");
});

it("opens a clicked request behind when the user went elsewhere while the file was read", async () => {
  const backend = new FakeBackend();
  const text = JSON.stringify(fileFromDraft(emptyDraft(), "A"));
  const digest = backend.seed(personal, "slow.request.json", text);
  const read = deferred<{ text: string; digest: string; reviewed: boolean }>();
  backend.read.mockImplementationOnce(() => read.promise);
  const { user } = await setup({ view: "webhooks" }, backend);
  await user.click(await screen.findByRole("treeitem", { name: "slow" }));
  hide();
  await act(async () => read.resolve({ text, digest, reviewed: true }));
  // Another tab is still in front.
  expect(screen.queryByRole("textbox", { name: "URL" })).toBeNull();
  expect(activePane(useWorkbench.getState().layout)).toEqual({ kind: "empty", id: "away" });
  back();
  expect(await screen.findByRole("textbox", { name: "URL" })).toBeVisible();
});

it("leaves a panel that was chosen while a clicked request was still being read", async () => {
  const backend = new FakeBackend();
  const text = JSON.stringify(fileFromDraft(emptyDraft(), "A"));
  const digest = backend.seed(personal, "slow.request.json", text);
  const read = deferred<{ text: string; digest: string; reviewed: boolean }>();
  backend.read.mockImplementationOnce(() => read.promise);
  const { user } = await setup({ view: "webhooks" }, backend);
  await user.click(await screen.findByRole("treeitem", { name: "slow" }));
  await user.click(screen.getByRole("button", { name: "WebSocket" }));
  await act(async () => read.resolve({ text, digest, reviewed: true }));
  expect(await within(body()).findByRole("status", { name: "WebSocket 메시지 개수" })).toBeInTheDocument();
  expect(useApiTabs.getState().tabs).toHaveLength(1);
});

it("opens the pane only for an address that names something", async () => {
  await setup({ view: "api" });
  await act(async () => void (await closeTargets(["page:tools"])));
  expect(readLink("/tools", { gateway: "ws://x" })).toBeUndefined();
  act(() => void applyLink(readLink("/tools", { view: "webhooks" })!));
  expect(await within(body()).findByRole("region", { name: "웹훅" })).toBeVisible();
});

it.each(["visible", "hidden", "api"] as const)(
  "shows a sent text that selects another converter (pane %s)",
  async (state) => {
    await setup({ view: "transforms", tool: "case" });
    render(<ToolsCommands />);
    fireEvent.change(await screen.findByRole("textbox", { name: "입력" }), { target: { value: "typed before" } });
    if (state === "hidden") hide();
    if (state === "api") showTools({ view: "api" });
    await act(async () => sendToTransforms('{"from":"shell"}', "terminal"));
    expect(await screen.findByRole("textbox", { name: "입력" })).toHaveValue('{"from":"shell"}');
    expect(screen.getByRole("combobox", { name: "변환 도구" })).toHaveValue("json-format");
  },
);

it("keeps the last converter and its input for the button that names none", async () => {
  const { user } = await setup({ view: "transforms", tool: "case" });
  fireEvent.change(await screen.findByRole("textbox", { name: "입력" }), { target: { value: "typed before" } });
  const open = () => user.click(screen.getByRole("button", { name: "변환 도구 열기" }));
  const kept = async () => {
    expect(await screen.findByRole("textbox", { name: "입력" })).toHaveValue("typed before");
    expect(screen.getByRole("combobox", { name: "변환 도구" })).toHaveValue("case");
  };
  hide();
  await open();
  await kept();
  showTools({ view: "webhooks" });
  await open();
  await kept();
});

const listener = { id: "one", port: 8081, lan: false, running: true, addresses: [] };
async function webhooks() {
  const wire = new ProjectWire();
  const { user } = await setup({ view: "webhooks" }, new FakeBackend(), wire);
  await waitFor(() => expect(wire.requests("webhooks.listeners")).toHaveLength(1));
  await act(async () => wire.reply("webhooks.listeners", { items: [listener] }));
  await screen.findByRole("button", { name: "규칙 저장" });
  const press = (name: string) => user.click(screen.getByRole("button", { name }));
  const again = async (name: string) => {
    hide();
    back();
    await press(name);
  };
  return { wire, press, again };
}

it.each([
  ["규칙 저장", "webhooks.rule_upsert", { id: "saved" }],
  ["수신 시작", "webhooks.start", listener],
  ["수신 중지", "webhooks.stop", {}],
] as const)("does not send %s again while the first is on its way", async (name, method, answer) => {
  const { wire, press, again } = await webhooks();
  await press(name);
  await again(name);
  expect(wire.requests(method)).toHaveLength(1);
  await act(async () => wire.reply(method, answer));
  await press(name);
  expect(wire.requests(method)).toHaveLength(2);
  // The identity that came while the screen was away is the saved rule's.
  if (method === "webhooks.rule_upsert")
    expect(wire.request(method, -1).params).toMatchObject({ rule: { id: "saved" } });
});

it("leaves a pane on screen as it is for an address that comes behind a dialog", async () => {
  await setup({ view: "api", tool: "websocket" });
  await within(body()).findByRole("status", { name: "WebSocket 메시지 개수" });
  act(() => void openTarget({ kind: "empty", id: "side" }, { place: "right" }));
  const dialog = document.body.appendChild(document.createElement("div"));
  dialog.setAttribute("role", "dialog");
  try {
    act(() => void applyLink(readLink("/tools", { view: "webhooks" })!, { outside: true }));
  } finally {
    dialog.remove();
  }
  const shown = () => within(body()).queryByRole("status", { name: "WebSocket 메시지 개수" });
  expect(shown()).not.toBeNull();
  act(() => void openTarget({ kind: "page", name: "tools" }, { fill: false }));
  expect(shown()).not.toBeNull();
});

it("takes the view of a behind address when a hidden pane is shown", async () => {
  await setup({ view: "api" });
  hide();
  const dialog = document.body.appendChild(document.createElement("div"));
  dialog.setAttribute("role", "dialog");
  try {
    act(() => void applyLink(readLink("/tools", { view: "webhooks" })!, { outside: true }));
  } finally {
    dialog.remove();
  }
  back();
  expect(await within(body()).findByRole("region", { name: "웹훅" })).toBeVisible();
});

it.each(["failed", "refused"])("does not read a named file again at every return (%s)", async (how) => {
  const backend = new FakeBackend();
  const text = JSON.stringify(fileFromDraft(emptyDraft(), "A"));
  backend.seed(personal, "named.request.json", text);
  const { openFile } = useApiTabs.getState();
  if (how === "failed") backend.read.mockRejectedValueOnce(new Error("gone"));
  else useApiTabs.setState({ openFile: () => undefined });
  try {
    await setup({ view: "api", root: "personal", path: "named.request.json" }, backend);
    await waitFor(() => expect(backend.read).toHaveBeenCalledOnce());
    await act(async () => {});
    hide();
    back();
    await act(async () => {});
    expect(backend.read).toHaveBeenCalledOnce();
  } finally {
    useApiTabs.setState({ openFile });
  }
  await act(async () => bumpCollections());
  await waitFor(() => expect(useApiTabs.getState().tabs.map((tab) => tab.path)).toEqual(["named.request.json"]));
});
