import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { NotesWire } from "../features/notes/test-wire";
import { useSettingsUi } from "../features/settings/open";
import type { StreamHandlers } from "../rpc/client-streams";
import type { SearchChunk } from "../rpc/gen/rpc";
import { RpcProvider } from "../rpc/RpcProvider";
import { TooltipProvider } from "../ui";
import { openTarget } from "../workbench/open";
import { resetWorkbench } from "../workbench/store";
import { Shell } from "./Shell";

vi.mock("../features/terminal/TerminalView", () => ({ TerminalView: () => <div /> }));
beforeEach(() => {
  resetWorkbench();
  localStorage.clear();
  useSettingsUi.setState({ tab: "general" });
  vi.spyOn(window, "scrollTo").mockImplementation(() => {});
  window.history.replaceState({}, "", "/notes");
});
afterEach(() => {
  cleanup();
  window.history.replaceState({}, "", "/");
});

const hit: SearchChunk = {
  scope: "notes",
  rev: "2",
  done: true,
  truncated: false,
  items: [{ root: "vault", path: "a.md", title: "Alpha", line: null, snippet: "owned result", rangesUtf16: [] }],
};

async function mount() {
  const wire = new NotesWire();
  Object.assign(wire.handlers, {
    "projects.list": () => ({ rev: "1", items: [] }),
    "terminal.list": () => ({ rev: "1", items: [] }),
    "agents.list": () => ({ rev: "1", items: [] }),
    "agents.profiles": () => ({ items: [] }),
    "search.saved": () => ({ rev: "1", items: [] }),
    "secrets.list": () => [{ name: "TOKEN", hasValue: false }],
    "secrets.status": () => ({ locked: false, keyMismatch: false }),
  });
  const streams: StreamHandlers[] = [];
  vi.spyOn(wire.client, "openStream").mockImplementation(async (_method, _params, handlers) => {
    streams.push(handlers);
    return { streamId: streams.length, result: { streamId: streams.length }, write() {}, end() {} };
  });
  render(
    <RpcProvider client={wire.client}>
      <TooltipProvider>
        <Shell />
      </TooltipProvider>
    </RpcProvider>,
  );
  await screen.findByRole("navigation", { name: "섹션" });
  const answer = (index: number) =>
    act(() => streams[index]!.onData(new TextEncoder().encode(`${JSON.stringify(hit)}\n`), () => {}));
  return { wire, streams, answer };
}
const away = () => act(async () => void openTarget({ kind: "run", id: "away" }));

test("the settings button opens a pane beside the list, also while storage is blocked", async () => {
  await mount();
  const settings = screen.getByRole("button", { name: "설정" });
  expect(settings).toHaveAttribute("aria-pressed", "false");
  for (const method of ["getItem", "setItem"] as const)
    vi.spyOn(Storage.prototype, method).mockImplementation(() => {
      throw Error("blocked");
    });
  fireEvent.click(settings);
  expect(await screen.findByRole("tablist", { name: "설정 탭" })).toBeVisible();
  expect(window.location.pathname).toBe("/notes");
  expect(settings).toHaveAttribute("aria-pressed", "true");
  await away();
  expect(settings).toHaveAttribute("aria-pressed", "false");
});

test("a search stays with its pane and runs once more when the user returns", async () => {
  const { streams, answer } = await mount();
  fireEvent.keyDown(window, { code: "KeyF", ctrlKey: true, shiftKey: true });
  const input = () => screen.getByRole("textbox", { name: "검색어" });
  await waitFor(() => expect(input()).toHaveFocus());
  fireEvent.change(input(), { target: { value: "owned" } });
  fireEvent.click(screen.getByRole("checkbox", { name: "대소문자 구분" }));
  fireEvent.click(screen.getByRole("button", { name: "검색" }));
  await waitFor(() => expect(streams).toHaveLength(1));
  answer(0);
  const row = () => screen.getByRole("button", { name: /Alpha.*a.md/ });
  fireEvent.click(row());
  fireEvent.change(screen.getByRole("textbox", { name: "검색 이름" }), { target: { value: "mine" } });
  await act(async () => void fireEvent.click(screen.getByRole("button", { name: "노트 열기" })));
  expect(screen.queryByRole("textbox", { name: "검색어" })).toBeNull();
  expect(streams).toHaveLength(1);
  await act(async () => void openTarget({ kind: "page", name: "search" }));
  expect(input()).toHaveValue("owned");
  expect(screen.getByRole("checkbox", { name: "대소문자 구분" })).toBeChecked();
  expect(screen.getByRole("textbox", { name: "검색 이름" })).toHaveValue("mine");
  await waitFor(() => expect(streams).toHaveLength(2));
  answer(1);
  expect(row()).toHaveAttribute("aria-pressed", "true");
  expect(streams).toHaveLength(2);
  // Asked for again while it is shown: the field takes the focus back.
  act(() => row().focus());
  fireEvent.keyDown(window, { code: "KeyF", ctrlKey: true, shiftKey: true });
  await waitFor(() => expect(input()).toHaveFocus());
});

test("a secret being typed is gone with its tab, its name stays, and neither is stored", async () => {
  await mount();
  useSettingsUi.setState({ tab: "secrets" });
  fireEvent.click(screen.getByRole("button", { name: "설정" }));
  const name = () => screen.getByRole("textbox", { name: "비밀 이름" });
  await screen.findByRole("textbox", { name: "비밀 이름" });
  await waitFor(() => expect(name()).toBeEnabled());
  fireEvent.change(name(), { target: { value: "TOKEN" } });
  fireEvent.change(screen.getByLabelText("비밀 값"), { target: { value: "fixture-secret" } });
  fireEvent.click(screen.getByRole("button", { name: "복구 문자열 입력" }));
  fireEvent.change(screen.getByLabelText("복구 문자열"), { target: { value: "fixture-recovery" } });
  expect(screen.getByLabelText("비밀 값")).toHaveAttribute("data-unkept");
  expect(screen.getByLabelText("복구 문자열")).toHaveAttribute("data-unkept");
  await away();
  expect(screen.queryByLabelText("비밀 값")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "설정" }));
  await waitFor(() => expect(name()).toHaveValue("TOKEN"));
  expect(screen.getByLabelText("비밀 값")).toHaveValue("");
  expect(screen.queryByLabelText("복구 문자열")).toBeNull();
  const stored = Object.keys(localStorage).map((key) => localStorage.getItem(key));
  expect(stored.join()).not.toMatch(/fixture-(secret|recovery)/);
});
