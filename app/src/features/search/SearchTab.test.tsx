import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ReactNode } from "react";
import { afterEach, expect, test, vi } from "vitest";
import { RpcError } from "../../rpc/client";
import type { StreamHandlers } from "../../rpc/client-streams";
import type { SearchChunk } from "../../rpc/gen/rpc";
import { RpcProvider } from "../../rpc/RpcProvider";
import { PaneContext } from "../../workbench/pane";
import { NotesWire } from "../notes/test-wire";
import { useCurrentProject } from "../projects/store";
import * as source from "../source/openFile";
import { SavedSearches } from "./SavedSearches";
import { SearchPage } from "./SearchPage";

afterEach(() => {
  cleanup();
  useCurrentProject.setState({ id: undefined });
});
const chunk = (rev: string): SearchChunk => ({
  scope: "notes",
  rev,
  done: true,
  truncated: false,
  items: [{ root: "vault", path: "a.md", title: "Alpha", line: null, snippet: "owned result", rangesUtf16: [] }],
});

const searchButton = () => screen.getByRole("button", { name: "검색" });

async function submitSearch(opened: readonly unknown[], expectedCount: number, button = searchButton()) {
  await userEvent.click(button);
  await waitFor(() => expect(opened).toHaveLength(expectedCount));
}

test("keeps_results_and_selection_while_refreshing", async () => {
  const wire = new NotesWire();
  wire.handlers["search.saved"] = () => ({ rev: "1", items: [] });
  const streams: StreamHandlers[] = [];
  vi.spyOn(wire.client, "openStream").mockImplementation(async (_m, _p, handlers) => {
    streams.push(handlers);
    return { streamId: streams.length, result: { streamId: streams.length }, write() {}, end() {} };
  });
  render(
    <RpcProvider client={wire.client}>
      <SearchPage />
    </RpcProvider>,
  );
  await userEvent.type(screen.getByRole("textbox", { name: "검색어" }), "owned");
  await submitSearch(streams, 1);
  act(() => streams[0]!.onData(new TextEncoder().encode(`${JSON.stringify(chunk("2"))}\n`), () => {}));
  const row = await screen.findByRole("button", { name: /Alpha.*a.md/ });
  await userEvent.click(row);
  expect(row).toHaveAttribute("aria-pressed", "true");
  act(() => {
    for (let i = 0; i < 3; i++) wire.emit("search.changed", { rev: "2" }, "2");
  });
  expect(streams).toHaveLength(1);
  act(() => wire.emit("search.changed", { rev: "3" }, "3"));
  await waitFor(() => expect(streams).toHaveLength(2));
  expect(screen.getByRole("button", { name: /Alpha.*a.md/ })).toHaveAttribute("aria-pressed", "true");
  expect(screen.getByText("owned result")).toBeVisible();
  act(() => streams[1]!.onData(new TextEncoder().encode(`${JSON.stringify(chunk("3"))}\n`), () => {}));
  expect(screen.getByRole("button", { name: /Alpha.*a.md/ })).toHaveAttribute("aria-pressed", "true");
});

async function searchFailing(code: ConstructorParameters<typeof RpcError>[0]) {
  const wire = new NotesWire();
  wire.handlers["search.saved"] = () => {
    throw new RpcError(code);
  };
  vi.spyOn(wire.client, "openStream").mockRejectedValue(new RpcError(code));
  render(
    <RpcProvider client={wire.client}>
      <SearchPage />
    </RpcProvider>,
  );
  await userEvent.type(screen.getByRole("textbox", { name: "검색어" }), "owned");
  await userEvent.click(searchButton());
}

test("search turned off by a config error says how to turn it back on, with no retry that cannot succeed", async () => {
  await searchFailing("search.disabled");
  // The search itself and the saved searches both fail with it, and both say what to do.
  await waitFor(() => expect(screen.getAllByRole("alert")).toHaveLength(2));
  for (const alert of screen.getAllByRole("alert")) {
    expect(alert).toHaveTextContent("검색 설정을 읽지 못해 검색을 껐습니다.");
    expect(alert).toHaveTextContent("설정 → 앱 진단 → [다시 설정]을 눌러 주세요.");
  }
  expect(screen.queryByRole("button", { name: "다시 시도" })).toBeNull();
});

test("any other search failure shows the message of its code with its action and still offers a retry", async () => {
  await searchFailing("search.invalid_regex");
  await waitFor(() => expect(screen.getAllByRole("alert")).toHaveLength(2));
  for (const alert of screen.getAllByRole("alert")) {
    expect(alert).toHaveTextContent("정규식이 올바르지 않습니다.");
    expect(alert).toHaveTextContent("괄호와 특수 문자를 확인해 주세요.");
  }
  expect(screen.getByRole("button", { name: "다시 시도" })).toBeEnabled();
});

const project = (id: string, name: string) => ({ id, name, path: `/w/${id}`, favorite: false, addedMs: 1 });
const codeChunk = (id: string): SearchChunk => ({
  scope: "code",
  rev: "1",
  done: true,
  truncated: false,
  items: [{ root: `project:${id}`, path: "src/a.ts", title: null, line: 3, snippet: "owned code", rangesUtf16: [] }],
});
async function scoped(current: string | undefined) {
  useCurrentProject.setState({ id: current });
  const wire = new NotesWire();
  wire.handlers["search.saved"] = () => ({
    rev: "1",
    items: [{ id: "s1", name: "다른 것", query: { ...savedQuery }, createdMs: 1 }],
  });
  wire.handlers["projects.list"] = () => ({ rev: "1", items: [project("p1", "Alpha"), project("p2", "Beta")] });
  const opened: { params: unknown; handlers: StreamHandlers }[] = [];
  vi.spyOn(wire.client, "openStream").mockImplementation(async (_m, params, handlers) => {
    opened.push({ params, handlers });
    return { streamId: opened.length, result: { streamId: opened.length }, write() {}, end() {} };
  });
  render(
    <RpcProvider client={wire.client}>
      <SearchPage />
    </RpcProvider>,
  );
  await userEvent.type(screen.getByRole("textbox", { name: "검색어" }), "owned");
  return { wire, opened };
}
const savedQuery = {
  text: "saved",
  scopes: ["notes", "code"],
  projectIds: ["p2"],
  regex: false,
  caseSensitive: false,
  limit: 100,
};

function answer(handlers: StreamHandlers, ...chunks: SearchChunk[]) {
  const lines = chunks.map((part) => JSON.stringify(part)).join("\n");
  act(() => handlers.onData(new TextEncoder().encode(`${lines}\n`), () => {}));
}

test("disabled notes explain the setting and only a separate project failure offers retry", async () => {
  const { opened } = await scoped(undefined);
  const submit = searchButton();
  await submitSearch(opened, 1, submit);
  const empty = { ...chunk("1"), items: [], done: false };
  answer(
    opened[0]!.handlers,
    { ...empty, warnings: ["notesDisabled"] },
    { ...empty, scope: "files", warnings: ["notesDisabled"] },
    codeChunk("p1"),
  );
  expect(screen.getByRole("alert")).toHaveTextContent(/노트 · 파일 이름 검색.*노트 설정.*\[notes\].*다시 설정/);
  expect(screen.getByRole("alert").textContent?.match(/다시 설정/g)).toHaveLength(1);
  expect(screen.queryByRole("button", { name: "다시 시도" })).toBeNull();
  expect(screen.getByRole("button", { name: /src\/a\.ts/ })).toBeEnabled();
  await submitSearch(opened, 2, submit);
  answer(
    opened[1]!.handlers,
    { ...empty, warnings: ["notesDisabled"] },
    { ...empty, scope: "files", warnings: ["notesDisabled", "projectsUnavailable"] },
    { ...empty, scope: "code", warnings: ["projectsUnavailable"], done: true },
  );
  expect(screen.getByRole("alert")).toHaveTextContent(/파일 이름.*프로젝트 목록.*코드.*프로젝트 목록/);
  expect(screen.queryByText("검색 결과가 없습니다.")).toBeNull();
  await userEvent.click(screen.getByRole("button", { name: "다시 시도" }));
  await waitFor(() => expect(opened).toHaveLength(3));
  answer(opened[2]!.handlers, chunk("2"));
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.getByText("owned result")).toBeVisible();
});

test("scope warnings keep other hits usable and remain distinct from truncation until a successful retry", async () => {
  const { wire, opened } = await scoped("p1");
  wire.docs.write(codeChunk("p1").items[0]!, "a\nb\nowned code");
  await submitSearch(opened, 1);
  const empty = { ...chunk("1"), items: [], done: false };
  answer(
    opened[0]!.handlers,
    { ...empty, warnings: ["indexUnavailable"] },
    { ...empty, scope: "files", warnings: ["listingUnavailable"], truncated: true },
    { ...empty, scope: "files", warnings: ["listingUnavailable", "scanIncomplete"] },
    codeChunk("p1"),
  );
  const alert = screen.getByRole("alert");
  expect(alert).toHaveTextContent(/노트.*색인/);
  expect(alert).toHaveTextContent(/파일 이름.*목록.*검사/);
  expect(alert.textContent?.match(/목록/g)).toHaveLength(1);
  expect(screen.getByText(/검색어를 더 구체적으로 입력하세요/)).toHaveTextContent("파일 이름");
  const hit = screen.getByRole("button", { name: /src\/a\.ts/ });
  await userEvent.click(hit);
  expect(hit).toHaveAttribute("aria-pressed", "true");
  await userEvent.click(screen.getByRole("button", { name: "다시 시도" }));
  await waitFor(() => expect(opened).toHaveLength(2));
  expect(opened[1]!.params).toEqual(opened[0]!.params);
  expect(hit).toHaveAttribute("aria-pressed", "true");
  answer(opened[1]!.handlers, { ...codeChunk("p1"), rev: "2" });
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.queryByText(/검색어를 더 구체적으로 입력하세요/)).toBeNull();
  expect(screen.getByRole("button", { name: /src\/a\.ts/ })).toHaveAttribute("aria-pressed", "true");
});

test("unavailable or truncated empty scopes never claim a successful empty search", async () => {
  const { opened } = await scoped("p1");
  const submit = searchButton();
  await submitSearch(opened, 1, submit);
  const empty = { ...chunk("1"), items: [] };
  answer(opened[0]!.handlers, { ...empty, warnings: ["indexUnavailable"] });
  expect(screen.queryByText("검색 결과가 없습니다.")).toBeNull();
  expect(screen.getByRole("alert")).toHaveTextContent(/노트.*색인/);
  await submitSearch(opened, 2, submit);
  answer(opened[1]!.handlers, { ...empty, truncated: true });
  expect(screen.queryByText("검색 결과가 없습니다.")).toBeNull();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.getByText(/검색어를 더 구체적으로 입력하세요/)).toHaveTextContent("노트");
  await submitSearch(opened, 3, submit);
  answer(opened[2]!.handlers, empty);
  expect(screen.getByText("검색 결과가 없습니다.")).toBeVisible();
});

test("a code result opens at its one-based UTF-16 column", async () => {
  const { wire, opened } = await scoped("p1");
  const open = vi.spyOn(source, "openFile").mockReturnValue(true);
  const answer = codeChunk("p1");
  const hit = answer.items[0]!;
  hit.columnUtf16 = 4;
  wire.docs.write(hit, "a\nb\n    owned code");
  await submitSearch(opened, 1);
  act(() => opened[0]!.handlers.onData(new TextEncoder().encode(`${JSON.stringify(answer)}\n`), () => {}));
  await userEvent.click(await screen.findByRole("button", { name: /src\/a\.ts/ }));
  await userEvent.click(await screen.findByRole("button", { name: "편집기로 열기" }));
  expect(open).toHaveBeenCalledWith(hit, { place: "preview", location: { line: 3, column: 5 } });
  open.mockRestore();
});

test("current project scope sends projectIds [current], keeps notes, and labels code hits with the project", async () => {
  const { opened } = await scoped("p1");
  const box = await screen.findByRole("checkbox", { name: "현재 프로젝트만: Alpha" });
  expect(box).toBeChecked();
  expect(screen.getByText("노트는 프로젝트에 속하지 않아 늘 전체 노트에서 찾습니다.")).toBeVisible();
  await submitSearch(opened, 1);
  expect(opened[0]!.params).toMatchObject({ projectIds: ["p1"], scopes: expect.arrayContaining(["notes"]) });
  act(() => opened[0]!.handlers.onData(new TextEncoder().encode(`${JSON.stringify(codeChunk("p1"))}\n`), () => {}));
  const row = await screen.findByRole("button", { name: /src\/a\.ts/ });
  expect(row).toHaveTextContent("Alpha");
});

test("turning the current project box off sends projectIds null", async () => {
  const { opened } = await scoped("p1");
  await userEvent.click(await screen.findByRole("checkbox", { name: "현재 프로젝트만: Alpha" }));
  expect(screen.queryByText("노트는 프로젝트에 속하지 않아 늘 전체 노트에서 찾습니다.")).toBeNull();
  await submitSearch(opened, 1);
  expect(opened[0]!.params).toMatchObject({ projectIds: null });
});

test("the notes hint is the box's description", async () => {
  await scoped("p1");
  expect(await screen.findByRole("checkbox", { name: "현재 프로젝트만: Alpha" })).toHaveAccessibleDescription(
    "노트는 프로젝트에 속하지 않아 늘 전체 노트에서 찾습니다.",
  );
});

test("a scope that follows the current project moves with it", async () => {
  const { opened } = await scoped("p1");
  expect(await screen.findByRole("checkbox", { name: "현재 프로젝트만: Alpha" })).toBeChecked();
  act(() => useCurrentProject.setState({ id: "p2" }));
  expect(screen.getByRole("checkbox", { name: "현재 프로젝트만: Beta" })).toBeChecked();
  await submitSearch(opened, 1);
  expect(opened[0]!.params).toMatchObject({ projectIds: ["p2"] });
});

test("choosing a current project turns the box on when there was none", async () => {
  await scoped(undefined);
  act(() => useCurrentProject.setState({ id: "p1" }));
  expect(screen.getByRole("checkbox", { name: "현재 프로젝트만: Alpha" })).toBeChecked();
});

test("an unchecked box stays unchecked when the current project changes", async () => {
  const { opened } = await scoped("p1");
  await userEvent.click(await screen.findByRole("checkbox", { name: "현재 프로젝트만: Alpha" }));
  act(() => useCurrentProject.setState({ id: "p2" }));
  expect(screen.getByRole("checkbox", { name: "현재 프로젝트만: Beta" })).not.toBeChecked();
  await submitSearch(opened, 1);
  expect(opened[0]!.params).toMatchObject({ projectIds: null });
});

test("a saved search's project stays when the current project changes", async () => {
  await scoped("p1");
  await userEvent.click(await screen.findByRole("button", { name: "다른 것" }));
  expect(await screen.findByRole("checkbox", { name: "이 프로젝트만: Beta" })).toBeChecked();
  act(() => useCurrentProject.setState({ id: undefined }));
  expect(screen.getByRole("checkbox", { name: "이 프로젝트만: Beta" })).toBeChecked();
});

test("without a current project there is no box and every project is searched", async () => {
  const { opened } = await scoped(undefined);
  expect(screen.queryByRole("checkbox", { name: /프로젝트만/ })).toBeNull();
  await submitSearch(opened, 1);
  expect(opened[0]!.params).toMatchObject({ projectIds: null });
});

test("a saved search keeps its own project, names it, and the box can widen then narrow to the current one", async () => {
  const { opened } = await scoped("p1");
  await userEvent.click(await screen.findByRole("button", { name: "다른 것" }));
  await waitFor(() => expect(opened).toHaveLength(1));
  expect(opened[0]!.params).toMatchObject({ projectIds: ["p2"], scopes: expect.arrayContaining(["notes"]) });
  const box = await screen.findByRole("checkbox", { name: "이 프로젝트만: Beta" });
  expect(box).toBeChecked();
  await userEvent.click(box);
  const widened = screen.getByRole("checkbox", { name: "현재 프로젝트만: Alpha" });
  expect(widened).not.toBeChecked();
  await userEvent.click(widened);
  await submitSearch(opened, 2);
  expect(opened[1]!.params).toMatchObject({ projectIds: ["p1"] });
});

test("renders as a named section landmark without nesting a second main landmark", async () => {
  await scoped(undefined);
  expect(screen.queryByRole("main")).toBeNull();
  expect(screen.getByRole("region", { name: "통합 검색" }).tagName).toBe("SECTION");
});

/** The screen in a pane that can leave the body and come back, as a tab that is hidden does. */
function pane(client: NotesWire["client"], id: number, screen: ReactNode) {
  const info = { id, key: `page:${id}`, active: true, holdsFocus: () => true };
  return (shown: boolean) => (
    <RpcProvider client={client}>
      {shown && <PaneContext.Provider value={info}>{screen}</PaneContext.Provider>}
    </RpcProvider>
  );
}

test("a search saved while its tab was hidden is listed and its name is emptied", async () => {
  const wire = new NotesWire();
  const items: unknown[] = [];
  wire.handlers["search.saved"] = () => ({ rev: String(items.length + 1), items: [...items] });
  let answer!: () => void;
  wire.handlers["search.save"] = ({ name, query }) =>
    new Promise((resolve) => {
      answer = () => {
        items.push({ id: "s1", name, query, createdMs: 1 });
        resolve({ rev: "2" });
      };
    });
  vi.spyOn(wire.client, "openStream").mockImplementation(async () => ({
    streamId: 1,
    result: { streamId: 1 },
    write() {},
    end() {},
  }));
  const page = pane(wire.client, 9003, <SearchPage />);
  const view = render(page(true));
  fireEvent.change(screen.getByRole("textbox", { name: "검색어" }), { target: { value: "owned" } });
  fireEvent.click(searchButton());
  const name = () => screen.getByRole("textbox", { name: "검색 이름" });
  fireEvent.change(name(), { target: { value: "mine" } });
  await waitFor(() => expect(screen.getByRole("button", { name: "검색 저장" })).toBeEnabled());
  fireEvent.click(screen.getByRole("button", { name: "검색 저장" }));
  await waitFor(() => expect(wire.requests("search.save")).toHaveLength(1));
  view.rerender(page(false));
  view.rerender(page(true));
  // A second press while the answer is held: the daemon would keep the search twice.
  await waitFor(() => expect(screen.getByRole("button", { name: "검색 저장" })).toBeEnabled());
  fireEvent.click(screen.getByRole("button", { name: "검색 저장" }));
  await act(async () => {});
  expect(wire.requests("search.save")).toHaveLength(1);
  await act(async () => answer());
  expect(await screen.findByRole("button", { name: "mine" })).toBeVisible();
  expect(name()).toHaveValue("");
});

test("a scope that followed the current project follows it also when it changed while the tab was hidden", async () => {
  useCurrentProject.setState({ id: "p1" });
  const wire = new NotesWire();
  wire.handlers["search.saved"] = () => ({ rev: "1", items: [] });
  wire.handlers["projects.list"] = () => ({ rev: "1", items: [project("p1", "Alpha"), project("p2", "Beta")] });
  const page = pane(wire.client, 9004, <SearchPage />);
  const view = render(page(true));
  expect(await screen.findByRole("checkbox", { name: "현재 프로젝트만: Alpha" })).toBeChecked();
  view.rerender(page(false));
  act(() => useCurrentProject.setState({ id: "p2" }));
  view.rerender(page(true));
  expect(await screen.findByRole("checkbox", { name: "현재 프로젝트만: Beta" })).toBeChecked();
});

test.each([false, true])(
  "a lost search save in a hidden pane never creates a second search (restart %s)",
  async (restart) => {
    const wire = new NotesWire();
    const query = {
      text: "owned",
      scopes: ["notes" as const],
      projectIds: null,
      regex: false,
      caseSensitive: false,
      limit: 50,
    };
    const items: unknown[] = [];
    wire.handlers["search.saved"] = () => ({ rev: String(items.length + 1), items: [...items] });
    let release!: () => void;
    wire.handlers["search.save"] = ({ name }) => {
      items.push({ id: "s1", name, query });
      return new Promise((resolve) => {
        release = () => resolve({ id: "s1", rev: "2" });
      });
    };
    const page = pane(wire.client, restart ? 9005 : 9006, <SavedSearches query={query} onSelect={vi.fn()} />);
    const view = render(page(true));
    await waitFor(() => expect(wire.requests("search.saved")).toHaveLength(1));
    if (restart) wire.client.daemonId = "previous";
    const name = () => screen.getByRole("textbox", { name: "검색 이름" });
    const save = () => fireEvent.click(screen.getByRole("button", { name: "검색 저장" }));
    fireEvent.change(name(), { target: { value: "mine" } });
    save();
    await waitFor(() => expect(wire.requests("search.save")).toHaveLength(1));
    view.rerender(page(false));
    await act(async () => {
      wire.close();
      release();
    });
    wire.handlers["search.save"] = () => ({ id: "s1", rev: "2" });
    await act(async () => wire.connect());
    view.rerender(page(true));
    expect(await screen.findByRole("button", { name: "mine" })).toBeVisible();
    expect(name()).toHaveValue("mine");
    await act(async () => {
      save();
    });
    const actions = wire.sent.filter((msg) => msg.method === "search.save");
    expect(actions).toHaveLength(restart ? 1 : 2);
    if (restart) {
      expect(await screen.findByRole("alert")).toHaveTextContent("결과를 확인");
      expect(name()).toHaveValue("mine");
      expect(wire.requests("search.saved").length).toBeGreaterThan(2);
    } else {
      expect(actions[1]).toMatchObject({ type: "lookup" });
      expect(name()).toHaveValue("");
    }
  },
);

test("a missing saved search permits one explicit new save only after a complete post-failure read", async () => {
  const wire = new NotesWire();
  const query = { ...savedQuery, scopes: ["notes" as const] };
  const page = pane(wire.client, 9010, <SavedSearches query={query} onSelect={vi.fn()} />);
  const empty = { rev: "1", items: [] };
  wire.handlers["search.saved"] = () => empty;
  wire.handlers["search.save"] = () => {
    throw new RpcError("connection_lost");
  };
  const view = render(page(true));
  await waitFor(() => expect(wire.requests("search.saved")).toHaveLength(1));
  const name = () => screen.getByRole("textbox", { name: "검색 이름" });
  const save = () => fireEvent.click(screen.getByRole("button", { name: "검색 저장" }));
  const fresh = () => screen.queryByRole("button", { name: "새 요청으로 저장" });
  fireEvent.change(name(), { target: { value: "my search" } });
  save();
  await screen.findByRole("alert");
  const first = wire.sent.find((msg) => msg.method === "search.save")!;
  let finish!: () => void;
  wire.handlers["search.saved"] = () =>
    new Promise((resolve) => {
      finish = () => resolve(empty);
    });
  wire.client.daemonId = "after-restart";
  save();
  await waitFor(() => expect(wire.requests("search.saved").length).toBeGreaterThan(1));
  expect(fresh()).toBeNull();
  expect(wire.requests("search.save")).toHaveLength(1);
  await act(async () => finish());
  await waitFor(() => expect(fresh()).toBeEnabled());
  expect(wire.requests("search.save")).toHaveLength(1);
  view.rerender(page(false));
  wire.handlers["search.saved"] = () => empty;
  view.rerender(page(true));
  await waitFor(() => expect(fresh()).toBeEnabled());
  fireEvent.change(name(), { target: { value: "another" } });
  expect(fresh()).toBeNull();
  fireEvent.change(name(), { target: { value: "my search" } });
  wire.handlers["search.save"] = () => ({ id: "s2", rev: "2" });
  fireEvent.click(fresh()!);
  await waitFor(() => expect(name()).toHaveValue(""));
  const saves = wire.sent.filter((msg) => msg.method === "search.save");
  expect(saves).toHaveLength(2);
  expect(saves[1]).toMatchObject({ type: "request", params: first.params });
  const firstId = Reflect.get(first, "clientRequestId");
  expect(firstId).toEqual(expect.any(String));
  expect(saves[1]).not.toMatchObject({ clientRequestId: firstId });
});

test("a failed saved-search recheck and an existing identical search both block a new save", async () => {
  const wire = new NotesWire();
  const query = { ...savedQuery, scopes: ["notes" as const] };
  const page = pane(wire.client, 9011, <SavedSearches query={query} onSelect={vi.fn()} />);
  wire.handlers["search.saved"] = () => ({ rev: "1", items: [] });
  wire.handlers["search.save"] = () => {
    throw new RpcError("result_unknown");
  };
  render(page(true));
  await waitFor(() => expect(wire.requests("search.saved")).toHaveLength(1));
  wire.handlers["search.saved"] = () => {
    throw new RpcError("internal");
  };
  fireEvent.change(screen.getByRole("textbox", { name: "검색 이름" }), { target: { value: "my search" } });
  fireEvent.click(screen.getByRole("button", { name: "검색 저장" }));
  await waitFor(() => expect(wire.requests("search.saved").length).toBeGreaterThan(1));
  expect(screen.queryByRole("button", { name: "새 요청으로 저장" })).toBeNull();
  wire.handlers["search.saved"] = () => ({ rev: "2", items: [{ id: "existing", name: "my search", query }] });
  fireEvent.click(await screen.findByRole("button", { name: "저장 목록 다시 확인" }));
  await screen.findByRole("button", { name: "my search" });
  expect(screen.queryByRole("button", { name: "새 요청으로 저장" })).toBeNull();
  expect(wire.requests("search.save")).toHaveLength(1);
});

test.each(["name", "query", "connection"])(
  "a different save cannot release an uncertain search by %s",
  async (change) => {
    const wire = new NotesWire();
    const query = { ...savedQuery, scopes: ["notes" as const] };
    const second = change === "query" ? { ...query, text: "another" } : query;
    const label = change === "query" ? "mine" : "other";
    const id = 9013 + ["name", "query", "connection"].indexOf(change);
    const page = (params: typeof query) => pane(wire.client, id, <SavedSearches query={params} onSelect={vi.fn()} />);
    const saved: unknown[] = [];
    const attempts = () => wire.sent.filter(({ method }) => method === "search.save");
    wire.handlers["search.saved"] = () => ({ rev: String(1 + saved.length), items: [...saved] });
    wire.handlers["search.save"] = () => {
      if (attempts().length === 1) {
        saved.push({ id: "a", name: "mine", query });
        if (change === "connection") {
          wire.close();
          return;
        }
        throw new RpcError("result_unknown");
      }
      if (attempts().length === 2) throw new RpcError("request_capacity");
      return { id: "a", rev: "2" };
    };
    const view = render(page(query)(true));
    await waitFor(() => expect(wire.requests("search.saved")).toHaveLength(1));
    const input = () => screen.getByRole("textbox", { name: "검색 이름" });
    const save = () => fireEvent.click(screen.getByRole("button", { name: "검색 저장" }));
    fireEvent.change(input(), { target: { value: " mine " } });
    save();
    await screen.findByRole("alert");
    if (change === "connection") {
      await act(async () => wire.connect());
      await waitFor(() => expect(wire.client.state).toBe("ready"));
    }
    view.rerender(page(second)(true));
    fireEvent.change(input(), { target: { value: label } });
    save();
    await waitFor(() => expect(screen.getByRole("alert")).toHaveTextContent("새 요청을 실행하지 않았습니다"));
    view.rerender(page(second)(false));
    view.rerender(page(query)(true));
    fireEvent.change(input(), { target: { value: "mine" } });
    if (change !== "connection") {
      expect(await screen.findByRole("button", { name: "저장 목록 다시 확인" })).toBeVisible();
      expect(screen.queryByRole("button", { name: "새 요청으로 저장" })).toBeNull();
    }
    save();
    await waitFor(() => expect(input()).toHaveValue(""));
    expect(attempts()).toHaveLength(3);
    expect(attempts()[2]).toMatchObject({
      type: "lookup",
      clientRequestId: Reflect.get(attempts()[0]!, "clientRequestId"),
    });
  },
);

test("a read started before the save cannot authorize a new search after result loss", async () => {
  const wire = new NotesWire();
  const query = { ...savedQuery, scopes: ["notes" as const] };
  const page = pane(wire.client, 9012, <SavedSearches query={query} onSelect={vi.fn()} />);
  let finish!: () => void;
  wire.handlers["search.saved"] = () =>
    new Promise((resolve) => {
      finish = () => resolve({ rev: "1", items: [] });
    });
  wire.handlers["search.save"] = () => {
    throw new RpcError("result_unknown");
  };
  render(page(true));
  await waitFor(() => expect(wire.requests("search.saved")).toHaveLength(1));
  fireEvent.change(screen.getByRole("textbox", { name: "검색 이름" }), { target: { value: "before" } });
  fireEvent.click(screen.getByRole("button", { name: "검색 저장" }));
  await screen.findByRole("alert");
  await act(async () => finish());
  await waitFor(() => expect(screen.getByRole("button", { name: "저장 목록 다시 확인" })).toBeEnabled());
  expect(screen.queryByRole("button", { name: "새 요청으로 저장" })).toBeNull();
  wire.handlers["search.saved"] = () => ({ rev: "1", items: [] });
  fireEvent.click(screen.getByRole("button", { name: "저장 목록 다시 확인" }));
  await screen.findByRole("button", { name: "새 요청으로 저장" });
  expect(wire.requests("search.save")).toHaveLength(1);
});
