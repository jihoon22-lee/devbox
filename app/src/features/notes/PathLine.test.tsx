import { createMemoryHistory, Outlet, RouterProvider } from "@tanstack/react-router";
import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { RpcProvider } from "../../rpc/RpcProvider";
import { buildRouter } from "../../shell/router";
import { TooltipProvider } from "../../ui";
import { resetWorkbench } from "../../workbench/store";
import { NotesRoute } from "./NotesRoute";
import { PathLine } from "./PathLine";
import { NotesWire } from "./test-wire";
import { newNoteFolder, useNoteList } from "./useNoteList";

const path = "운영/장애/장애 기록.md";
const notes = [
  { path: "운영/장애/나.md", title: "Na" },
  { path, title: "장애 기록" },
  { path: "운영/장애/가.md", title: "" },
  { path: "운영/점검.md", title: "점검" },
  { path: "운영/장애/지난/옛.md", title: "옛" },
];
const opened = vi.fn();
const initial = useNoteList.getState();

beforeEach(() => {
  resetWorkbench();
  opened.mockClear();
  useNoteList.setState(initial, true);
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const line = (popout = false, list = notes) => (
  <PathLine
    path={path}
    title="장애 기록"
    notes={list}
    popout={popout}
    onOpen={opened}
    onSubPage={() => {}}
    onRelated={() => {}}
  />
);
const nav = () => within(screen.getByRole("navigation", { name: "노트 경로" }));
const menu = async (folder: string) => {
  await userEvent.click(nav().getByRole("button", { name: folder }));
  return screen.getAllByRole("menuitem");
};

test("a folder's button lists its own notes in the order of the tree, the shown one marked", async () => {
  render(line());
  expect(screen.getByRole("navigation", { name: "노트 경로" })).toHaveTextContent("보관함/운영/장애/장애 기록");
  const items = await menu("장애");
  expect(items.map((item) => item.textContent)).toEqual(["가", "Na", "장애 기록", "폴더 목록에서 보기"]);
  expect(items[2]).toHaveAttribute("aria-current", "page");
  expect(items[0]).not.toHaveAttribute("aria-current");
  await userEvent.click(items[0]!);
  await waitFor(() => expect(opened).toHaveBeenCalledWith("운영/장애/가.md"));
});

test("a menu holds 100 notes and still ends with the way to the list", async () => {
  const many = Array.from({ length: 130 }, (_, i) => ({
    path: `운영/장애/${String(i).padStart(3, "0")}.md`,
    title: "같은 제목",
  }));
  render(line(false, many));
  const items = await menu("장애");
  expect(items).toHaveLength(101);
  expect(items[100]).toHaveTextContent("폴더 목록에서 보기");
});

test("a popout has no way to the list", async () => {
  render(line(true));
  expect((await menu("운영")).map((item) => item.textContent)).toEqual(["점검"]);
});

test("a folder with only folders says that it holds no note", async () => {
  render(line(true, [{ path: "운영/장애/지난/옛.md", title: "옛" }]));
  const items = await menu("운영");
  expect(items.map((item) => item.textContent)).toEqual(["이 폴더에는 노트가 없습니다."]);
  expect(items[0]).toHaveAttribute("aria-disabled", "true");
});

test("a line that does not fit folds the folders in the middle until they are asked for", async () => {
  vi.spyOn(HTMLElement.prototype, "scrollWidth", "get").mockReturnValue(500);
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(200);
  render(line());
  expect(screen.getByRole("navigation", { name: "노트 경로" })).toHaveTextContent("보관함/…/장애/장애 기록");
  await userEvent.click(nav().getByRole("button", { name: "줄인 폴더 보기" }));
  expect(screen.getByRole("navigation", { name: "노트 경로" })).toHaveTextContent("보관함/운영/장애/장애 기록");
  // The whole line takes more lines rather than being cut, and the keyboard goes on from what appeared.
  expect(screen.getByRole("navigation", { name: "노트 경로" })).toHaveAttribute("data-wrap");
  expect(screen.getByRole("navigation", { name: "노트 경로" })).not.toHaveAttribute("data-whole");
  expect(nav().getByRole("button", { name: "운영" })).toHaveFocus();
});

test("[폴더 목록에서 보기] from another section shows the folder chosen in the folder tree", async () => {
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(400);
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(260);
  const wire = new NotesWire();
  wire.tree = [
    { path: "운영", dir: true, title: "" },
    { path: "운영/장애", dir: true, title: "" },
    { path, dir: false, title: "장애 기록" },
  ];
  useNoteList.setState({ tab: "activity", query: "찾던 글", collapsed: new Set(["운영", "운영/장애"]) });
  const history = createMemoryHistory({ initialEntries: ["/runs"] });
  const router = buildRouter(
    {
      frame: () => (
        <>
          {line()}
          <Outlet />
        </>
      ),
      pages: { "/notes": { component: NotesRoute } },
      popouts: [],
    },
    history,
  );
  render(
    <TooltipProvider>
      <RpcProvider client={wire.client}>
        <RouterProvider router={router} />
      </RpcProvider>
    </TooltipProvider>,
  );
  await screen.findByRole("navigation", { name: "노트 경로" });
  const items = await menu("장애");
  await userEvent.click(items.at(-1)!);
  await waitFor(() => expect(history.location.pathname).toBe("/notes"));
  await act(async () => vi.dynamicImportSettled());
  expect(await screen.findByRole("tab", { name: "폴더" })).toHaveAttribute("aria-selected", "true");
  expect(useNoteList.getState().query).toBe("");
  const list = within(await screen.findByRole("log", { name: "노트 목록" }));
  const folder = await list.findByTitle("운영/장애");
  expect(folder).toHaveAttribute("aria-current", "true");
  expect(folder).toHaveAttribute("aria-expanded", "true");
  expect(newNoteFolder()).toBe("운영/장애");
});
