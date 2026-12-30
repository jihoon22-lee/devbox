import { undo } from "@codemirror/commands";
import { EditorState, StateEffect } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { act, cleanup, fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { RpcError } from "../../rpc/client";
import type { AgentTask, Run } from "../../rpc/gen/rpc";
import { useToasts } from "../../ui";
import { findPane } from "../../workbench/layout";
import { resetWorkbench, useWorkbench } from "../../workbench/store";
import { keyId } from "../documents/offlineJournal";
import { useDocuments } from "../documents/store";
import { askRelated, insertRelated, type Related } from "./linkRelated";
import { noteKey } from "./notePaths";
import { useNoteViews } from "./noteViews";
import { showNotes } from "./test-pane";
import { NotesWire } from "./test-wire";

const PATH = "장애.md";
const PROJECT: Related = { link: { kind: "project", id: "p1" }, name: "devbox", detail: "" };
const HOSTILE = "a](https://x) [b";
const run = (id: string, defId: string, code: number): Run =>
  ({
    id,
    projectId: "p1",
    defId,
    kind: "task",
    state: "exited",
    exit: { code },
    startedMs: Date.UTC(2026, 11, 24, 5, 3, 13),
  }) as Run;
const task = (id: string, title: string) =>
  ({ id, title, profile: "claude", state: "waiting", prompt: "", followUps: [], updatedMs: 1 }) as unknown as AgentTask;
let wire: NotesWire;

beforeEach(() => {
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(400);
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(260);
  resetWorkbench();
  localStorage.clear();
  useToasts.setState({ items: [] });
  useNoteViews.setState({ modes: {}, last: "edit" });
  wire = new NotesWire();
  wire.docs.write(noteKey(PATH), "앞 뒤");
  wire.tree = [{ path: PATH, dir: false, title: "장애" }];
  wire.handlers["projects.list"] = () => ({
    rev: "1",
    items: [{ id: "p1", name: "devbox", path: "/home/me/devbox", favorite: false, addedMs: 1 }],
  });
  wire.handlers["agents.list"] = () => ({ rev: "1", items: [task("t1", "디스크 고치기"), task("t2", HOSTILE)] });
  wire.handlers["agents.profiles"] = () => ({
    rev: "1",
    items: [{ id: "claude", label: "Claude Code", hooks: "claude" }],
  });
  wire.handlers["runtime.runs"] = () => ({ rev: "1", items: [run("a1", "test", 1), run("run-1", "bad", 0)] });
  wire.handlers["notes.insert_preview"] = ({ text }) => ({
    text: String(text).replaceAll("hunter2", "[REDACTED]"),
    masked: 0,
    path: "노트.md",
    rev: null,
  });
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const doc = () => Object.values(useDocuments.getState().docs).find((d) => keyId(d.key) === keyId(noteKey(PATH)));
const view = () => {
  const article = screen.getByRole("article", { name: "노트 장애", hidden: true });
  return EditorView.findFromDOM(within(article).getByRole("textbox", { name: "노트 편집기", hidden: true }))!;
};
const text = () => view().state.doc.toString();
const button = () => screen.findByRole("button", { name: "관련 작업 연결" });
const dialog = () => within(screen.getByRole("dialog", { name: "관련 작업 연결" }));
const group = (name: string) => within(dialog().getByRole("region", { name }));

async function openNote() {
  showNotes(wire);
  await userEvent.click(await screen.findByRole("button", { name: "장애" }, { timeout: 15_000 }));
  // The header can be ready while the body is still loading.
  const editor = await screen.findByRole("textbox", { name: "노트 편집기" }, { timeout: 10_000 });
  await waitFor(() => expect(editor).toHaveAttribute("aria-readonly", "false"));
  await waitFor(async () => expect(await button()).toBeEnabled());
}
async function openDialog(cursor = 2) {
  await openNote();
  act(() => view().dispatch({ selection: { anchor: cursor } }));
  await userEvent.click(await button());
  await dialog().findByRole("button", { name: /디스크 고치기/ });
}
/** Presses the one of the group, or the one of that name, and waits until its link is in the note. */
async function choose(of: string, name?: RegExp) {
  await userEvent.click(group(of).getByRole("button", { name }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
}
async function takeAway() {
  const leaseId = doc()!.leaseId!;
  await wire.docs.call("documents.take", {
    key: noteKey(PATH),
    policy: { kind: "note" },
    windowId: "popout-note-1",
  });
  act(() => wire.emit("documents.lease_lost", { key: noteKey(PATH), leaseId }));
  await waitFor(() => expect(doc()?.state).toBe("ReadOnly"));
}

test("projects, tasks and runs are told apart, and the name filters them", async () => {
  await openDialog();
  expect(group("프로젝트").getByRole("button")).toHaveTextContent("devbox/home/me/devbox");
  expect(group("에이전트 작업").getAllByRole("button")[0]).toHaveTextContent("디스크 고치기Claude Code · 입력 대기");
  // The run whose ID no link can hold is not offered.
  const runs = group("실행").getAllByRole("button");
  expect(runs).toHaveLength(1);
  expect(runs[0]).toHaveTextContent(
    `test 실행종료 코드 1 · ${new Date(Date.UTC(2026, 11, 24, 5, 3, 13)).toLocaleString("ko-KR")} · devbox`,
  );
  await userEvent.type(dialog().getByRole("searchbox", { name: "이름으로 찾기" }), "TEST");
  expect(dialog().getAllByRole("button")).toEqual([runs[0]]);
  expect(group("프로젝트").getByText("고를 것이 없습니다.")).toBeVisible();
});

test("a personal run shows its owner and links to its own run ID", async () => {
  wire.handlers["runtime.runs"] = () => ({
    rev: "1",
    items: [run("a1", "test", 1), { ...run("b2", "test", 1), projectId: null }],
  });
  await openDialog();
  await choose("실행", /test 실행.*개인/);
  expect(text()).toBe("앞 [test 실행](devbox:run/b2)뒤");
});

test("the link goes to the cursor with its name as text, and one undo takes it away", async () => {
  await openDialog();
  act(() =>
    view().dispatch({ changes: { from: 0, insert: "더 " }, selection: { anchor: 4 }, userEvent: "input.type" }),
  );
  await choose("에이전트 작업", /a\]\(https/);
  expect(text()).toBe("더 앞 [a\\](https://x) \\[b](devbox:task/t2)뒤");
  await waitFor(() => expect(view().hasFocus).toBe(true));
  act(() => void undo(view()));
  expect(text()).toBe("더 앞 뒤");
  // Also right behind a letter typed this very moment.
  act(() => {
    view().dispatch({ changes: { from: 4, insert: "x" }, selection: { anchor: 5 }, userEvent: "input.type" });
    expect(insertRelated(doc()!.id, PROJECT)).toBeUndefined();
  });
  expect(text()).toBe("더 앞 x[devbox](devbox:project/p1)뒤");
  act(() => void undo(view()));
  expect(text()).toBe("더 앞 x뒤");
});

test("a filtered related link is reported as a refusal", async () => {
  await openNote();
  act(() => {
    const lock = EditorState.changeFilter.of(() => false);
    view().dispatch({ effects: StateEffect.appendConfig.of(lock) });
    expect(insertRelated(doc()!.id, PROJECT)).toMatch(/본문/);
  });
  expect(text()).toBe("앞 뒤");
});

test("a stored value in a title does not reach the note, and without the masking there is no link", async () => {
  wire.handlers["agents.list"] = () => ({ rev: "1", items: [task("t1", "디스크 고치기  hunter2")] });
  await openDialog();
  const mask = wire.handlers["notes.insert_preview"]!;
  wire.handlers["notes.insert_preview"] = () => {
    throw new RpcError("secrets_locked");
  };
  await userEvent.click(group("에이전트 작업").getByRole("button"));
  expect(await dialog().findByRole("alert")).toHaveTextContent(
    "링크를 넣지 못했습니다. 비밀 값을 아직 열지 못했습니다.",
  );
  expect(text()).toBe("앞 뒤");
  wire.handlers["notes.insert_preview"] = mask;
  await choose("에이전트 작업");
  expect(text()).toBe("앞 [디스크 고치기 \\[REDACTED\\]](devbox:task/t1)뒤");
});

test("two presses are one link, and a dialog closed meanwhile puts none in", async () => {
  const waiting: (() => void)[] = [];
  const mask = wire.handlers["notes.insert_preview"]!;
  wire.handlers["notes.insert_preview"] = (params) =>
    new Promise((resolve) => waiting.push(() => resolve(mask(params))));
  const answer = () => act(async () => waiting.splice(0).forEach((resolve) => void resolve()));
  await openDialog();
  await userEvent.click(group("프로젝트").getByRole("button"));
  await userEvent.click(group("실행").getByRole("button"));
  await waitFor(() => expect(waiting).toHaveLength(1));
  await userEvent.keyboard("{Escape}");
  await answer();
  expect(text()).toBe("앞 뒤");
  await userEvent.click(await button());
  await userEvent.dblClick(await dialog().findByRole("button", { name: /^devbox/ }));
  await waitFor(() => expect(waiting).toHaveLength(1));
  await answer();
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(text()).toBe("앞 [devbox](devbox:project/p1)뒤");
});

test("a syllable open at the press of the button stands whole in front of the link", async () => {
  await openNote();
  const { contentDOM } = view();
  fireEvent.compositionStart(contentDOM);
  act(() =>
    view().dispatch({
      changes: { from: 2, insert: "하" },
      selection: { anchor: 3 },
      userEvent: "input.type.compose",
    }),
  );
  await userEvent.click(await button());
  await dialog().findByRole("button", { name: /^devbox/ });
  // The dialog takes the focus, which ends the syllable.
  fireEvent.compositionEnd(contentDOM);
  await choose("프로젝트");
  expect(text()).toBe("앞 하[devbox](devbox:project/p1)뒤");
  expect(doc()?.text).toBe(text());
});

test("inside a fence the link goes below it", async () => {
  const fenced = "```\ncode\n```\n";
  wire.docs.write(noteKey(PATH), fenced);
  await openDialog(6);
  await choose("실행");
  expect(text()).toBe("```\ncode\n```\n\n[test 실행](devbox:run/a1)\n");
});

test("a list that cannot be read leaves the others", async () => {
  wire.handlers["runtime.runs"] = () => {
    throw new RpcError("internal");
  };
  await openDialog();
  expect(await group("실행").findByRole("alert")).toHaveTextContent("예상하지 못한 문제가 생겼습니다.");
  await choose("프로젝트");
  expect(text()).toBe("앞 [devbox](devbox:project/p1)뒤");
});

test("twenty of a list are shown, and the name finds the others", async () => {
  wire.handlers["runtime.runs"] = () => ({
    rev: "1",
    items: Array.from({ length: 25 }, (_, index) => run(`r${index}`, `job-${index}`, 0)),
  });
  await openDialog();
  await waitFor(() => expect(group("실행").getAllByRole("button")).toHaveLength(20));
  await userEvent.type(dialog().getByRole("searchbox"), "job-24");
  expect(group("실행").getAllByRole("button")).toHaveLength(1);
});

test("a note another window took meanwhile keeps its text, and the reason is said", async () => {
  await openDialog();
  await takeAway();
  await userEvent.click(group("프로젝트").getByRole("button"));
  expect(await dialog().findByRole("alert")).toHaveTextContent(
    "링크를 넣지 못했습니다. 다른 창에서 편집 중입니다. [여기로 가져오기]를 먼저 누르세요.",
  );
  expect(text()).toBe("앞 뒤");
});

test("another document in the place of the note, and a syllable that is composed, take no link", async () => {
  await openNote();
  const first = doc()!;
  fireEvent.compositionStart(view().contentDOM);
  expect(insertRelated(first.id, PROJECT)).toMatch(/입력하는 중/);
  fireEvent.compositionEnd(view().contentDOM);
  act(() => {
    useDocuments.getState().close(first.key);
    useDocuments.getState().open(first.key, first.policy);
  });
  await waitFor(() => expect(doc()?.state).toBe("Clean"));
  expect(doc()?.id).not.toBe(first.id);
  expect(insertRelated(first.id, PROJECT)).toMatch(/닫혔습니다/);
  expect(text()).toBe("앞 뒤");
});

test("in the reading view it is off, and the link that was put in opens there without starting anything", async () => {
  wire.handlers["runtime.get"] = () => ({ rev: "1", run: run("a1", "test", 1) });
  wire.handlers["notes.render"] = () => ({ html: '<p><a href="devbox:run/a1">test 실행</a></p>', mermaid: [] });
  await openDialog();
  await choose("실행");
  await userEvent.click(screen.getByRole("button", { name: "읽기" }));
  expect(await button()).toBeDisabled();
  expect(await button()).toHaveAttribute("title", "편집이나 원문 보기에서 넣을 수 있습니다.");
  await userEvent.click(await screen.findByRole("link", { name: "test 실행" }));
  await waitFor(() => expect(findPane(useWorkbench.getState().layout, "run:a1")).toBeDefined());
  for (const method of ["runtime.start", "agents.start"]) expect(wire.requests(method)).toEqual([]);
});

test("what the palette asks for opens the dialog of that note", async () => {
  await openNote();
  act(() => askRelated(PATH));
  expect(await screen.findByRole("dialog", { name: "관련 작업 연결" })).toBeVisible();
});
