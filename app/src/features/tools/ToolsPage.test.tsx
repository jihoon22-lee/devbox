import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { ApiBackendProvider } from "./api/backend";
import { emptyDraft, setBodyKind } from "./api/model/draft";
import { fileFromDraft } from "./api/model/fileDraft";
import { prepareApiQuit } from "./api/quitGuard";
import { useApiTabs } from "./api/store";
import { FakeBackend } from "./api/test-backend";
import { bumpCollections } from "./api/useCollections";
import { type ToolsSearch, toolsSearch } from "./search";
import { ToolsView } from "./ToolsPage";

afterEach(() => {
  cleanup();
  useApiTabs.getState().reset();
  window.innerWidth = 1280;
});
function setup(search: ToolsSearch = { view: "api" }) {
  render(
    <ApiBackendProvider backend={new FakeBackend()}>
      <ToolsView search={search} projectId={undefined} navigate={() => {}} />
    </ApiBackendProvider>,
  );
}

it("tools_list_has_four_groups", async () => {
  setup();
  const list = screen.getByRole("complementary", { name: "목록" });
  const groups = within(list)
    .getAllByRole("heading", { level: 2 })
    .map((h) => h.textContent);
  expect(groups).toEqual(["API 컬렉션", "웹훅", "변환 도구", "개발 환경 점검"]);
  expect(await within(list).findByRole("tree", { name: "개인 컬렉션" })).toBeInTheDocument();
});

it("narrow_width_stacks_response_below", () => {
  act(() => {
    useApiTabs.getState().openNew({ kind: "personal" });
  });
  window.innerWidth = 1100;
  setup();
  expect(screen.getByRole("separator", { name: "요청·응답 크기 조절" })).toHaveAttribute(
    "aria-orientation",
    "vertical",
  );
  act(() => {
    window.innerWidth = 1099;
    window.dispatchEvent(new Event("resize"));
  });
  expect(screen.getByRole("separator", { name: "요청·응답 크기 조절" })).toHaveAttribute(
    "aria-orientation",
    "horizontal",
  );
  expect(screen.getByRole("separator", { name: "요청·응답 크기 조절" }).parentElement).toHaveAttribute(
    "data-dir",
    "column",
  );
  act(() => {
    window.innerWidth = 1100;
    window.dispatchEvent(new Event("resize"));
  });
  expect(screen.getByRole("separator", { name: "요청·응답 크기 조절" }).parentElement).toHaveAttribute(
    "data-dir",
    "row",
  );
});

it.each([
  ["HTTP", undefined, "쿼리 추가"],
  ["GraphQL", undefined, "GraphQL 쿼리"],
  ["WebSocket", "websocket", "하위 프로토콜"],
  ["SSE", "sse", "Last-Event-ID"],
  ["gRPC", "grpc", "gRPC 대상"],
  ["MCP", "mcp", "연결 방식"],
] as const)("request_kind_shows_only_its_panel: %s", async (kind, tool, field) => {
  const tabs = useApiTabs.getState();
  const key = tabs.openNew({ kind: "personal" });
  tabs.update(key, { draft: kind === "GraphQL" ? setBodyKind(emptyDraft(), "graphql") : emptyDraft() });
  setup({ view: "api", tool });
  if (kind === "HTTP") expect(await screen.findByRole("button", { name: field })).toBeInTheDocument();
  else expect(await screen.findByLabelText(field)).toBeInTheDocument();
  for (const label of ["GraphQL 쿼리", "하위 프로토콜", "Last-Event-ID", "gRPC 대상", "연결 방식"]) {
    if (label !== field) expect(screen.queryByLabelText(label)).not.toBeInTheDocument();
  }
  if (kind !== "HTTP") expect(screen.queryByRole("button", { name: "쿼리 추가" })).not.toBeInTheDocument();
  for (const name of ["WebSocket", "SSE", "gRPC", "MCP"]) {
    expect(screen.queryByRole("region", { name })).toBe(kind === name ? screen.getByRole("region", { name }) : null);
  }
  expect(screen.queryByRole("tablist", { name: "요청 설정" }) !== null).toBe(!tool);
});

it("grpc_and_mcp_tools_open_from_the_list_and_search", async () => {
  const seen: unknown[] = [];
  const { rerender } = render(
    <ApiBackendProvider backend={new FakeBackend()}>
      <ToolsView search={{ view: "api" }} projectId={undefined} navigate={(next) => seen.push(next)} />
    </ApiBackendProvider>,
  );
  const list = screen.getByRole("complementary", { name: "목록" });
  within(list).getByRole("button", { name: "gRPC" }).click();
  within(list).getByRole("button", { name: "MCP 서버 시험" }).click();
  expect(seen).toEqual([
    { view: "api", tool: "grpc" },
    { view: "api", tool: "mcp" },
  ]);
  expect(toolsSearch({ view: "api", tool: "grpc" })).toEqual({ view: "api", tool: "grpc" });
  expect(toolsSearch({ view: "api", tool: "mcp" })).toEqual({ view: "api", tool: "mcp" });
  for (const [tool, label] of [
    ["grpc", "gRPC 대상"],
    ["mcp", "연결 방식"],
  ] as const) {
    rerender(
      <ApiBackendProvider backend={new FakeBackend()}>
        <ToolsView search={{ view: "api", tool }} projectId={undefined} navigate={() => {}} />
      </ApiBackendProvider>,
    );
    expect(await screen.findByLabelText(label)).toBeInTheDocument();
  }
});

it("tools_list_environment_summary_names_the_current_environment", () => {
  setup();
  expect(screen.getByText("환경 · 없음")).toBeInTheDocument();
  act(() => useApiTabs.getState().setEnvironment({ name: "dev", variables: [] }));
  expect(screen.getByText("환경 · dev")).toBeInTheDocument();
});

it.each(["same", "other", "none"])(
  "a request path arriving during native close retries only the current route (%s)",
  async (route) => {
    const backend = new FakeBackend();
    const root = { kind: "personal" } as const;
    const first = "first.request.json";
    const next = route === "same" ? first : route === "other" ? "other.request.json" : undefined;
    const text = JSON.stringify(fileFromDraft(emptyDraft(), "A"));
    const digest = backend.seed(root, first, text);
    if (next && next !== first) backend.seed(root, next, text);
    let release!: () => void;
    backend.read.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          release = () => resolve({ text, digest, reviewed: true });
        }),
    );
    const view = (path?: string) => (
      <ApiBackendProvider backend={backend}>
        <ToolsView search={{ view: "api", root: "personal", path }} projectId={undefined} navigate={() => {}} />
      </ApiBackendProvider>
    );
    const { rerender } = render(view(first));
    expect(backend.read).toHaveBeenCalledOnce();
    const owner = new AbortController();
    try {
      act(() => {
        expect(prepareApiQuit(owner.signal)).toBeUndefined();
      });
      rerender(view(next));
      await act(async () => release());
      expect(useApiTabs.getState().tabs).toHaveLength(0);
      expect(backend.read).toHaveBeenCalledOnce();
    } finally {
      await act(async () => owner.abort());
    }
    expect(useApiTabs.getState().tabs.map((tab) => tab.path)).toEqual(next ? [next] : []);
    await act(async () => bumpCollections());
    expect(backend.read.mock.calls.map(([, path]) => path)).toEqual(next ? [first, next] : [first]);
    expect(backend.send).not.toHaveBeenCalled();
    expect(backend.write).not.toHaveBeenCalled();
  },
);

it("a collection click from before quit cannot replace a new name draft after rollback", async () => {
  const backend = new FakeBackend();
  const root = { kind: "personal" } as const;
  const text = JSON.stringify(fileFromDraft(emptyDraft(), "A"));
  const digest = backend.seed(root, "first.request.json", text);
  let finish!: () => void;
  backend.read.mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        finish = () => resolve({ text, digest, reviewed: true });
      }),
  );
  useApiTabs.getState().openNew(root);
  render(
    <ApiBackendProvider backend={backend}>
      <ToolsView search={{ view: "api" }} projectId={undefined} navigate={() => {}} />
    </ApiBackendProvider>,
  );
  fireEvent.click(await screen.findByRole("treeitem", { name: "first" }));
  expect(backend.read).toHaveBeenCalledOnce();
  const owner = new AbortController();
  try {
    act(() => {
      expect(prepareApiQuit(owner.signal)).toBeUndefined();
    });
  } finally {
    await act(async () => owner.abort());
  }
  fireEvent.click(screen.getByRole("button", { name: "새 요청으로 저장" }));
  const input = screen.getByLabelText("요청 이름");
  fireEvent.change(input, { target: { value: "after rollback" } });
  await act(async () => finish());
  expect(input).toBeInTheDocument();
  expect(input).toHaveValue("after rollback");
  expect(useApiTabs.getState().tabs).toHaveLength(1);
});

it.each(["edited", "composing"])("a route retry cannot discard a new name (%s)", async (mode) => {
  const backend = new FakeBackend();
  const root = { kind: "personal" } as const;
  const path = "retry.request.json";
  const text = JSON.stringify(fileFromDraft(emptyDraft(), "A"));
  const digest = backend.seed(root, path, text);
  let finish!: () => void;
  backend.read.mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        finish = () => resolve({ text, digest, reviewed: true });
      }),
  );
  useApiTabs.getState().openNew(root);
  const owner = new AbortController();
  try {
    act(() => {
      expect(prepareApiQuit(owner.signal)).toBeUndefined();
    });
    render(
      <ApiBackendProvider backend={backend}>
        <ToolsView search={{ view: "api", root: "personal", path }} projectId={undefined} navigate={() => {}} />
      </ApiBackendProvider>,
    );
    expect(backend.read).not.toHaveBeenCalled();
  } finally {
    await act(async () => owner.abort());
  }
  expect(backend.read).toHaveBeenCalledOnce();
  fireEvent.click(screen.getByRole("button", { name: "새 요청으로 저장" }));
  const name = screen.getByLabelText("요청 이름");
  if (mode === "edited") fireEvent.change(name, { target: { value: "new name" } });
  else fireEvent.compositionStart(name);
  await act(async () => finish());
  expect(name).toBeInTheDocument();
  if (mode === "composing") {
    fireEvent.compositionEnd(name);
    fireEvent.change(name, { target: { value: "new name" } });
  }
  expect(name).toHaveValue("new name");
  expect(useApiTabs.getState().tabs).toHaveLength(1);
  fireEvent.click(screen.getByRole("button", { name: "취소" }));
  await act(async () => bumpCollections());
  expect(useApiTabs.getState().tabs.at(-1)?.path).toBe(path);
});
