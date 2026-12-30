import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ComponentProps } from "react";
import { RpcProvider } from "../../rpc/RpcProvider";
import { TooltipProvider, useToasts } from "../../ui";
import { AgentDataProvider } from "../agents/AgentData";
import { useCurrentProject } from "../projects/store";
import { FolderView } from "./FolderView";
import { FolderWire, file, page, toastTitles, view } from "./test-wire";

// CodeMirror measures text, which jsdom cannot.
beforeAll(() => {
  Object.defineProperties(Range.prototype, {
    getClientRects: { configurable: true, value: () => [] },
    getBoundingClientRect: { configurable: true, value: () => new DOMRect() },
  });
});
beforeEach(() => useToasts.setState({ items: [] }));

const textbox = async () => (await screen.findByRole("textbox")).textContent;

type More = Partial<ComponentProps<typeof FolderView>> & { closed?: boolean };

function show(props: More = {}) {
  const wire = new FolderWire();
  // `closed` takes the view away and leaves the cache, as closing its dialog does.
  const element = ({ closed, ...more }: More) => (
    <TooltipProvider>
      <RpcProvider client={wire.client}>
        <AgentDataProvider>
          {!closed && <FolderView target={{ session: "s1" }} {...props} {...more} />}
        </AgentDataProvider>
      </RpcProvider>
    </TooltipProvider>
  );
  const rendered = render(element({}));
  return { wire, rerender: (more: More) => rendered.rerender(element(more)) };
}
async function opened(wire: FolderWire, path?: string, git?: boolean) {
  await wire.answer("folders.open", view("v1", path, git));
}

test("the path is shortened and [새로고침] reads the view again without opening another", async () => {
  const { wire } = show();
  await wire.answer("system.info", { homeDir: "/home/u" });
  await opened(wire);
  expect(await screen.findByText("~/notes")).toHaveAttribute("title", "/home/u/notes");
  await wire.answer("folders.tree", page(["a.txt", "file"]));
  await userEvent.click(screen.getByRole("button", { name: "새로고침" }));
  expect((await wire.sends("folders.tree", 2)).params).toMatchObject({ view: "v1", dir: "" });
  expect(wire.requests("folders.open")).toHaveLength(1);
  expect(screen.queryByRole("button", { name: /저장|이름 바꾸기|삭제/ })).not.toBeInTheDocument();
});

const refresh = () => userEvent.click(screen.getByRole("button", { name: "새로고침" }));

test("[새로고침] of a task's folder without Git asks again, and finds the repository", async () => {
  const { wire } = show({ target: { task: "t1" } });
  await opened(wire, "/home/u/notes", false);
  await wire.answer("folders.tree", page(["a.txt", "file"]));
  await refresh();
  expect((await wire.sends("folders.open", 2)).params).toEqual({ task: "t1" });
  await wire.answer("folders.open", view("v1"), 2);
  expect(await screen.findByRole("tab", { name: "변경" })).toBeVisible();
});

test("[새로고침] asks again for a shell only while the shell is still in this folder", async () => {
  const { wire, rerender } = show({ currentPath: "/home/u/other" });
  await opened(wire, "/home/u/notes", false);
  await wire.answer("folders.tree", page(["a.txt", "file"]));
  await refresh();
  // Elsewhere, or not known: the view must not follow unasked.
  rerender({ currentPath: undefined });
  await refresh();
  expect(wire.requests("folders.open")).toHaveLength(1);
  rerender({ currentPath: "/home/u/notes" });
  await refresh();
  await wire.sends("folders.open", 2);
});

test("a reconnect reads the same view again and does not open the folder again", async () => {
  const { wire } = show();
  await opened(wire);
  await wire.answer("folders.tree", page(["a.txt", "file"]));
  await act(async () => wire.close());
  await act(async () => wire.connect());
  expect((await wire.sends("folders.tree", 2)).params).toMatchObject({ view: "v1" });
  expect(wire.requests("folders.open")).toHaveLength(1);
});

test("a lost view is opened again once, and a second failure waits for [다시 열기]", async () => {
  const { wire } = show();
  await opened(wire);
  await wire.answer("folders.tree", page(["sub", "directory"]));
  await userEvent.click(screen.getByRole("button", { name: "sub" }));
  await wire.answer("folders.tree", page(["a.txt", "file"]), 2);
  await userEvent.click(screen.getByRole("button", { name: "새로고침" }));
  await wire.sends("folders.tree", 4);
  await wire.refuse("folders.tree", "folders.not_found", 2);
  await wire.refuse("folders.tree", "folders.not_found", 3);
  await wire.sends("folders.open", 2);
  await wire.refuse("folders.open", "folders.gone", -1, { path: "/home/u/notes" });
  expect(await screen.findByText(/폴더가 없어졌거나/)).toBeVisible();
  expect(wire.requests("folders.open")).toHaveLength(2);
  await userEvent.click(screen.getByRole("button", { name: "다시 열기" }));
  await wire.answer("folders.open", view("v3"), 3);
  expect(screen.queryByText(/폴더가 없어졌거나/)).not.toBeInTheDocument();
});

test("a reopened view that answers nothing is not reopened by itself", async () => {
  const { wire } = show();
  await opened(wire);
  await wire.sends("folders.tree");
  await wire.refuse("folders.tree", "folders.not_found");
  await wire.answer("folders.open", view("v2", "/home/u/elsewhere"), 2);
  expect(await screen.findByText("지금 폴더로 다시 열었습니다.")).toBeVisible();
  expect((await wire.sends("folders.tree", 2)).params).toMatchObject({ view: "v2" });
  await wire.refuse("folders.tree", "folders.not_found");
  expect(await screen.findByRole("button", { name: "다시 열기" })).toBeVisible();
  expect(screen.getByText("폴더 보기가 닫혔습니다.")).toBeVisible();
  expect(screen.queryByText("지금 폴더로 다시 열었습니다.")).not.toBeInTheDocument();
  expect(wire.requests("folders.open")).toHaveLength(2);
});

test("a view that has answered gets its own reopen, silent about an unchanged path", async () => {
  const { wire } = show();
  await opened(wire);
  await wire.sends("folders.tree");
  await wire.refuse("folders.tree", "folders.gone");
  await wire.answer("folders.open", view("v2"), 2);
  await wire.answer("folders.tree", page(["a.txt", "file"]), 2);
  expect(screen.queryByText("지금 폴더로 다시 열었습니다.")).not.toBeInTheDocument();
  // A restarted daemon knows no view, and the screen's cache is emptied for it.
  wire.daemonId = "restarted";
  await act(async () => wire.close());
  await act(async () => wire.connect());
  await wire.sends("folders.tree", 3);
  await wire.refuse("folders.tree", "folders.not_found");
  await wire.sends("folders.open", 3);
});

test("a shell that moved keeps the open file until [현재 폴더로 바꾸기]", async () => {
  const { wire, rerender } = show({ currentPath: "/home/u/notes" });
  await opened(wire);
  await wire.answer("folders.tree", page(["a.txt", "file"]));
  await userEvent.click(screen.getByRole("button", { name: "a.txt" }));
  await wire.answer("folders.read", file("kept text"));
  expect(screen.queryByText("셸이 다른 폴더로 옮겼습니다.")).not.toBeInTheDocument();
  rerender({ currentPath: "/home/u/other" });
  expect(screen.getByText("셸이 다른 폴더로 옮겼습니다.")).toBeVisible();
  expect(await textbox()).toContain("kept text");
  expect(wire.requests("folders.open")).toHaveLength(1);
  await userEvent.click(screen.getByRole("button", { name: "현재 폴더로 바꾸기" }));
  await wire.answer("folders.open", view("v2", "/home/u/other"), 2);
  expect(screen.queryByRole("textbox")).not.toBeInTheDocument();
  expect(screen.queryByText("지금 폴더로 다시 열었습니다.")).not.toBeInTheDocument();
});

test("a link is only marked and reads nothing", async () => {
  const { wire } = show();
  await opened(wire);
  await wire.answer("folders.tree", page(["out", "symlink"]));
  expect(screen.getByText("링크")).toBeVisible();
  await userEvent.click(screen.getByText("out"));
  expect(screen.queryByRole("button", { name: /out/ })).not.toBeInTheDocument();
  expect(wire.requests("folders.read")).toHaveLength(0);
});

test("a file that cannot be shown says why", async () => {
  const { wire } = show();
  await opened(wire);
  await wire.answer("folders.tree", page(["a", "file"], ["b", "file"], ["c", "file"]));
  const cases = [
    ["a", "too_large", "파일이 너무 커서 볼 수 없습니다."],
    ["b", "binary", "텍스트가 아닌 파일이라 볼 수 없습니다."],
    ["c", "encoding", "UTF-8이 아닌 파일이라 볼 수 없습니다."],
  ] as const;
  for (const [index, [name, reason, text]] of cases.entries()) {
    await userEvent.click(screen.getByRole("button", { name }));
    await wire.answer("folders.read", file(null, reason), index + 1);
    expect(screen.getByText(text)).toBeVisible();
  }
});

test("a folder that may not be read says so at its place, and further pages are asked for", async () => {
  const { wire } = show();
  await opened(wire);
  await wire.answer("folders.tree", {
    ...page(["locked", "directory"]),
    nextCursor: { after: "locked", rev: "r" },
  });
  await userEvent.click(screen.getByRole("button", { name: "locked" }));
  await wire.sends("folders.tree", 2);
  await wire.refuse("folders.tree", "folders.no_permission");
  expect(await screen.findByText("이 항목을 읽을 권한이 없습니다.")).toBeVisible();
  await userEvent.click(screen.getByRole("button", { name: "파일 더 보기" }));
  expect((await wire.sends("folders.tree", 3)).params).toMatchObject({ cursor: { after: "locked", rev: "r" } });
  await wire.answer("folders.tree", page(["z.txt", "file"]), 3);
  expect(screen.getByRole("button", { name: "z.txt" })).toBeVisible();
  expect(wire.requests("folders.open")).toHaveLength(1);
});

type Flags = { filtered?: boolean; repository?: boolean; link?: boolean; submodule?: boolean };
const change = (path: string, status: string, more: Flags = {}) => ({
  path,
  status,
  filtered: false,
  repository: false,
  link: false,
  submodule: false,
  ...more,
});

test("changes show patches, new files, and why something cannot be shown", async () => {
  const { wire } = show();
  await opened(wire);
  await userEvent.click(await screen.findByRole("tab", { name: "변경" }));
  await wire.answer("folders.changes", {
    items: [
      change("old.txt", "modified", { filtered: true }),
      change("big.txt", "deleted"),
      change("new.txt", "untracked"),
      change("vendor", "untracked", { repository: true }),
    ],
    truncated: true,
  });
  expect(screen.getByText("Git 필터를 쓰는 파일은 바뀌지 않았어도 바뀐 것으로 보일 수 있습니다.")).toBeVisible();
  expect(screen.getByText("항목이 많아 일부만 보입니다.")).toBeVisible();

  await userEvent.click(screen.getByRole("button", { name: /old\.txt/ }));
  expect((await wire.sends("folders.patch")).params).toEqual({ view: "v1", path: "old.txt" });
  await wire.answer("folders.patch", { patch: "", truncated: false, missing: true });
  expect(screen.getByText("이 파일의 이전 내용은 아직 받아 오지 않아 볼 수 없습니다.")).toBeVisible();

  await userEvent.click(screen.getByRole("button", { name: /big\.txt/ }));
  await wire.sends("folders.patch", 2);
  await wire.refuse("folders.patch", "folders.diff_too_large");
  expect(await screen.findByText("변경이 너무 커서 볼 수 없습니다.")).toBeVisible();

  await userEvent.click(screen.getByRole("button", { name: /new\.txt/ }));
  await wire.answer("folders.read", file("brand new"));
  expect(await textbox()).toContain("brand new");

  await userEvent.click(screen.getByRole("button", { name: /vendor/ }));
  expect(screen.getByText("안에 있는 다른 Git 저장소입니다.")).toBeVisible();
  expect(wire.requests("folders.read")).toHaveLength(1);
});

test("a new link and an added submodule say what they are and are not read", async () => {
  const { wire } = show({ only: "changes" });
  await opened(wire);
  await wire.answer("folders.changes", {
    items: [change("new-link", "untracked", { link: true }), change("module", "added", { submodule: true })],
    truncated: false,
  });
  await userEvent.click(screen.getByRole("button", { name: /new-link/ }));
  expect(screen.getByText("링크입니다.")).toBeVisible();
  await userEvent.click(screen.getByRole("button", { name: /module/ }));
  expect(screen.getByText("하위 모듈입니다.")).toBeVisible();
  expect(wire.requests("folders.read")).toHaveLength(0);
});

test("a patch is shown read-only, and a cut one says so", async () => {
  const { wire } = show({ only: "changes" });
  await opened(wire);
  await wire.answer("folders.changes", { items: [change("a.txt", "modified")], truncated: false });
  await userEvent.click(screen.getByRole("button", { name: /a\.txt/ }));
  await wire.answer("folders.patch", {
    patch: "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1 +1 @@\n-before\n+after\n",
    truncated: true,
    missing: false,
  });
  expect(screen.getByText("after")).toBeVisible();
  expect(screen.getByText("항목이 많아 일부만 보입니다.")).toBeVisible();
  expect(screen.queryByRole("tab")).not.toBeInTheDocument();
  expect(screen.queryByRole("button", { name: /스테이징|버리기/ })).not.toBeInTheDocument();
});

test("a folder without Git hides the changes tab, and says so where only changes are shown", async () => {
  const tabs = show();
  await opened(tabs.wire, "/home/u/notes", false);
  expect(await screen.findByRole("tab", { name: "파일" })).toBeVisible();
  expect(screen.queryByRole("tab", { name: "변경" })).not.toBeInTheDocument();
});

test("only changes of a folder without Git asks for nothing", async () => {
  const { wire } = show({ only: "changes" });
  await opened(wire, "/home/u/notes", false);
  expect(await screen.findByText("Git 저장소가 아니라 변경을 볼 수 없습니다.")).toBeVisible();
  expect(wire.requests("folders.changes")).toHaveLength(0);
});

const patchOf = (line: string) => ({
  patch: `diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1 +1 @@\n-before\n+${line}\n`,
  truncated: false,
  missing: false,
});

test("a second opening reads the folder again instead of showing what it held before", async () => {
  const { wire, rerender } = show();
  await opened(wire);
  await wire.answer("folders.tree", page(["a.txt", "file"]));
  await userEvent.click(screen.getByRole("button", { name: "a.txt" }));
  await wire.answer("folders.read", file("old text"));
  await userEvent.click(screen.getByRole("tab", { name: "변경" }));
  await wire.answer("folders.changes", { items: [change("a.txt", "modified")], truncated: false });
  await userEvent.click(screen.getByRole("button", { name: /a\.txt/ }));
  await wire.answer("folders.patch", patchOf("first"));

  rerender({ closed: true });
  rerender({});
  // The daemon answers the same ID for a live view of the same folder.
  await wire.answer("folders.open", view("v1"), 2);
  await wire.answer("folders.tree", page(["a.txt", "file"], ["b.txt", "file"]), 2);
  expect(screen.getByRole("button", { name: "b.txt" })).toBeVisible();
  await userEvent.click(screen.getByRole("button", { name: "a.txt" }));
  await wire.answer("folders.read", file("new text"), 2);
  expect(await textbox()).toContain("new text");
  await userEvent.click(screen.getByRole("tab", { name: "변경" }));
  const later = [change("a.txt", "modified"), change("c.txt", "untracked")];
  await wire.answer("folders.changes", { items: later, truncated: false }, 2);
  expect(screen.getByRole("button", { name: /c\.txt/ })).toBeVisible();
  await userEvent.click(screen.getByRole("button", { name: /a\.txt/ }));
  await wire.answer("folders.patch", patchOf("second"), 2);
  expect(screen.getByText("second")).toBeVisible();
});

test("following the shell away and back reads the first folder again", async () => {
  const { wire, rerender } = show({ currentPath: "/home/u/notes" });
  await opened(wire);
  await wire.answer("folders.tree", page(["a.txt", "file"]));
  rerender({ currentPath: "/home/u/other" });
  await userEvent.click(screen.getByRole("button", { name: "현재 폴더로 바꾸기" }));
  await wire.answer("folders.open", view("v2", "/home/u/other"), 2);
  await wire.answer("folders.tree", page(["x.txt", "file"]), 2);
  rerender({ currentPath: "/home/u/notes" });
  await userEvent.click(screen.getByRole("button", { name: "현재 폴더로 바꾸기" }));
  await wire.answer("folders.open", view("v1"), 3);
  expect((await wire.sends("folders.tree", 3)).params).toMatchObject({ view: "v1" });
});

test("a refused [현재 폴더로 바꾸기] keeps the folder that was open", async () => {
  const { wire } = show({ currentPath: "/home/u/secret" });
  await opened(wire);
  await wire.answer("folders.tree", page(["a.txt", "file"]));
  await userEvent.click(screen.getByRole("button", { name: "현재 폴더로 바꾸기" }));
  await wire.sends("folders.open", 2);
  await wire.refuse("folders.open", "folders.private", -1, { path: "/home/u/secret" });
  expect(screen.getByText("Devbox가 쓰는 폴더는 열 수 없습니다.")).toBeVisible();
  // Nothing to add, so nothing stands before the button.
  expect(screen.getByRole("button", { name: "다시 열기" }).previousElementSibling).toBeNull();
  expect(screen.getByRole("button", { name: "a.txt" })).toBeVisible();
});

test("a lost view that could not be replaced is not left as if it were still reopening", async () => {
  const { wire } = show({ currentPath: "/home/u/secret" });
  await opened(wire);
  await wire.sends("folders.tree");
  await wire.refuse("folders.tree", "folders.not_found");
  await wire.sends("folders.open", 2);
  await userEvent.click(screen.getByRole("button", { name: "현재 폴더로 바꾸기" }));
  await wire.sends("folders.open", 3);
  await wire.refuse("folders.open", "folders.private", -1, { path: "/home/u/secret" });
  expect(screen.getByRole("button", { name: "다시 열기" })).toBeVisible();
  expect(screen.queryByText("폴더 보기를 다시 여는 중…")).not.toBeInTheDocument();
});

test("while a lost view reopens it is a status, and open folders stay open", async () => {
  const { wire } = show();
  await opened(wire);
  await wire.answer("folders.tree", page(["sub", "directory"]));
  await userEvent.click(screen.getByRole("button", { name: "sub" }));
  await wire.answer("folders.tree", page(["in.txt", "file"]), 2);
  await userEvent.click(screen.getByRole("button", { name: "새로고침" }));
  await wire.sends("folders.tree", 4);
  await wire.refuse("folders.tree", "folders.not_found", 2);
  expect(screen.getByRole("status")).toHaveTextContent("폴더 보기를 다시 여는 중…");
  expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  await wire.answer("folders.open", view("v2"), 2);
  await wire.answer("folders.tree", page(["sub", "directory"]), 5);
  expect(screen.getByRole("button", { name: "sub" })).toHaveAttribute("aria-expanded", "true");
  expect((await wire.sends("folders.tree", 6)).params).toMatchObject({ view: "v2", dir: "sub" });
});

test("a refused next page says so beside its button and is scrolled into view", async () => {
  // jsdom has no scrolling of its own.
  const scrolled = vi.fn();
  Element.prototype.scrollIntoView = scrolled;
  const { wire } = show();
  await opened(wire);
  await wire.answer("folders.tree", { ...page(["a.txt", "file"]), nextCursor: { after: "a.txt", rev: "r" } });
  const more = screen.getByRole("button", { name: "파일 더 보기" });
  await userEvent.click(more);
  await wire.sends("folders.tree", 2);
  await wire.refuse("folders.tree", "folders.state_changed");
  const alert = screen.getByRole("alert");
  expect(screen.getByRole("list").compareDocumentPosition(alert)).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
  expect(scrolled).toHaveBeenCalledWith({ block: "nearest" });
  Reflect.deleteProperty(Element.prototype, "scrollIntoView");
});

test("a connection lost while opening is worded for reading", async () => {
  const { wire } = show();
  await wire.sends("folders.open");
  await act(async () => wire.close());
  expect(await screen.findByText("연결이 끊겨 폴더를 열지 못했습니다.")).toBeVisible();
  expect(screen.getByText("연결되면 다시 여세요.")).toBeVisible();
});

test("only files shows no tabs and asks for no changes", async () => {
  const { wire } = show({ only: "files" });
  await opened(wire);
  await wire.answer("folders.tree", page(["a.txt", "file"]));
  expect(screen.getByRole("button", { name: "a.txt" })).toBeVisible();
  expect(screen.queryByRole("tab")).not.toBeInTheDocument();
  expect(wire.requests("folders.changes")).toHaveLength(0);
});

const noTasks = (wire: FolderWire) => wire.answer("agents.list", { items: [], rev: "1" });
const OFFER = "보기만 할 수 있습니다. 고치려면 프로젝트로 등록하세요.";
const registered = {
  items: [{ id: "a", name: "A", path: "/home/u/A", favorite: false, addedMs: 1 }],
  rev: "1",
};

test.each([
  ["/home/u/A", false],
  ["/home/u/A/sub", false],
  ["/home/u/A-2", true],
])("registration is offered for %s: %s", async (path, offered) => {
  const { wire } = show();
  await opened(wire, path);
  await screen.findByRole("button", { name: "새로고침" });
  await noTasks(wire);
  // Unknown list: nothing is offered yet.
  expect(screen.queryByText(OFFER)).not.toBeInTheDocument();
  await wire.answer("projects.list", registered);
  await waitFor(() => expect(screen.queryByText(OFFER) !== null).toBe(offered));
});

test("[프로젝트로 등록] adds this folder and leaves the list scope alone", async () => {
  useCurrentProject.getState().set("a");
  const { wire } = show();
  await opened(wire, "/home/u/A-2");
  await noTasks(wire);
  await wire.answer("projects.list", registered);
  await userEvent.click(await screen.findByRole("button", { name: "프로젝트로 등록" }));
  expect((await wire.sends("projects.add")).params).toEqual({ path: "/home/u/A-2" });
  const added = { id: "b", name: "A-2", path: "/home/u/A-2", favorite: false, addedMs: 2 };
  await wire.answer("projects.add", added);
  await wire.answer("projects.list", { items: [...registered.items, added], rev: "2" }, 2);
  await waitFor(() => expect(screen.queryByText(OFFER)).not.toBeInTheDocument());
  expect(toastTitles()).toContain("프로젝트로 등록했습니다: A-2");
  expect(useToasts.getState().items.at(-1)?.body).toBe(
    "이미 연 작업과 터미널은 그대로입니다. 새로 시작하는 작업부터 프로젝트의 설정을 씁니다.",
  );
  expect(useCurrentProject.getState().id).toBe("a");
});

test("a refused registration is told and can be tried again; canRegister false offers nothing", async () => {
  const { wire, rerender } = show();
  await opened(wire);
  await noTasks(wire);
  await wire.answer("projects.list", registered);
  await userEvent.click(await screen.findByRole("button", { name: "프로젝트로 등록" }));
  await wire.sends("projects.add");
  await wire.refuse("projects.add", "internal");
  await waitFor(() => expect(useToasts.getState().items.at(-1)?.tone).toBe("danger"));
  expect(screen.getByRole("button", { name: "프로젝트로 등록" })).toBeEnabled();
  rerender({ canRegister: false });
  expect(screen.queryByText(OFFER)).not.toBeInTheDocument();
});
