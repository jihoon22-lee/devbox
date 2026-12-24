import { act, cleanup, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeAll, expect, test, vi } from "vitest";
import { activePane, targetsIn } from "../../workbench/layout";
import { closeTargets, openTarget } from "../../workbench/open";
import { useWorkbench } from "../../workbench/store";
import { documentTarget, targetKey } from "../../workbench/target";
import { useDocuments } from "../documents/store";
import { openFile } from "./openFile";
import { useSource } from "./store";
import { a, b, changed, measureText, resetSource, show, type } from "./test-source";

beforeAll(measureText);
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  resetSource();
});
const layout = () => useWorkbench.getState().layout;
const shown = () => layout().tabs.flatMap((tab) => targetsIn(tab.root));
const editorIn = async (key: typeof a) => {
  const at = () => document.querySelector<HTMLElement>(`[data-pane-target='${targetKey(documentTarget(key))}']`)!;
  await waitFor(() => expect(at()).not.toBeNull());
  return within(at()).findByRole("textbox", { name: "코드 편집기" });
};
const tools = async () => {
  fireEvent.click(await screen.findByRole("button", { name: "Git 도구" }));
  return screen.findByRole("region", { name: "Git 도구 · owned" });
};
const git = () => act(() => void openTarget({ kind: "source", projectId: "p" }));
const panel = (name: string) => screen.getByRole("button", { name });

test("a location opens its file in a tab of its own and leaves the change chosen in the Git tools", async () => {
  const { wire, router } = show({ area: true });
  wire.handlers["git.status"] = () => changed({ path: "a.ts" });
  await screen.findByRole("button", { name: "a.ts" });
  fireEvent.click(screen.getByRole("tab", { name: "변경" }));
  fireEvent.doubleClick(
    await within(screen.getByRole("region", { name: "스테이징하지 않음" })).findByRole("button", { name: "a.ts" }),
  );
  await screen.findByRole("region", { name: "소스 변경 내용" });
  await act(() => router.navigate({ to: "/source", search: { root: "project:p", path: "a.ts", line: 1, column: 1 } }));
  expect(await editorIn(a)).toBeVisible();
  expect(activePane(layout())).toEqual(documentTarget(a));
  git();
  expect(panel("선택한 변경 · a.ts")).toHaveAttribute("aria-pressed", "true");
});

test("opening files, a refused claim and a cancelled quick open leave the chosen panel alone", async () => {
  const { wire } = show({ area: true });
  wire.docs.failing.set("documents.claim", "files.not_found");
  await tools();
  const log = panel("커밋 기록");
  expect(log).toHaveAttribute("aria-pressed", "true");
  for (const name of ["작업 폴더 정리", "의존성 점검"]) expect(panel(name)).toHaveAttribute("aria-pressed", "false");
  // No file of the project has been in front yet, so there is nothing to blame.
  expect(panel("줄별 변경 기록")).toBeDisabled();
  fireEvent.click(panel("의존성 점검"));
  fireEvent.click(panel("빠른 열기 · Ctrl+P"));
  fireEvent.keyDown(await screen.findByRole("textbox", { name: "파일 이름" }), { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(wire.requests("documents.claim")).toHaveLength(0);
  act(() => void openFile(a));
  await waitFor(() => expect(useDocuments.getState().find(a)?.error).toBe("files.not_found"));
  wire.docs.failing.clear();
  act(() => void openFile(b));
  await waitFor(() => expect(useDocuments.getState().find(b)?.text).toBe("beta"));
  git();
  expect(panel("의존성 점검")).toHaveAttribute("aria-pressed", "true");
});

test("history, blame of the last file, cleanup, dependencies and conflicts are reachable", async () => {
  const { wire } = show({ area: true });
  wire.handlers["git.cleanup_candidates"] = () => [];
  wire.handlers["git.worktrees"] = () => [];
  wire.handlers["git.conflicts"] = () => [];
  wire.handlers["deps.list"] = () => ({ fingerprint: "locks", locks: [], dependencies: [] });
  fireEvent.click(await screen.findByRole("button", { name: "a.ts" }));
  await editorIn(a);
  expect(useSource.getState().recent).toEqual([a]);
  await tools();
  await screen.findByRole("region", { name: "커밋 기록" });
  await waitFor(() => expect(wire.requests("git.log")).toEqual([{ target: { projectId: "p" }, limit: 50, skip: 0 }]));
  fireEvent.click(panel("줄별 변경 기록"));
  await waitFor(() => expect(wire.requests("git.blame")).toEqual([{ target: { projectId: "p" }, path: "a.ts" }]));
  fireEvent.click(panel("작업 폴더 정리"));
  await screen.findByText("정리할 수 있는 대상이 없습니다.");
  fireEvent.click(panel("의존성 점검"));
  await screen.findByRole("region", { name: "의존성" });
  await waitFor(() => expect(wire.requests("deps.list")).toEqual([{ projectId: "p" }]));
  fireEvent.click(panel("충돌 해결"));
  await screen.findByRole("dialog", { name: "충돌 해결" });
  await screen.findByText("현재 충돌 파일이 없습니다.");
});

test("the pane stays until the durable draft choice is made", async () => {
  const { wire } = show({ area: true });
  fireEvent.click(await screen.findByRole("button", { name: "a.ts" }));
  const editor = await editorIn(a);
  await waitFor(() => expect(editor).toHaveTextContent("alpha"));
  type(editor, " draft");
  act(() => void closeTargets([targetKey(documentTarget(a))]));
  const dialog = await screen.findByRole("dialog", { name: "저장하지 않은 파일" });
  expect(useDocuments.getState().find(a)?.text).toBe("alpha draft");
  fireEvent.click(within(dialog).getByRole("button", { name: "초안 유지" }));
  await waitFor(() => expect(shown()).toEqual([]));
  expect(wire.docs.journals.get(JSON.stringify([a.root, a.path]))).toMatchObject({ text: "alpha draft" });
  expect(wire.docs.count("documents.save")).toBe(0);
});

test.each(["tab", "delete"])("the %s close decision cannot discard a successor's recovery", async (action) => {
  const { wire } = show({ area: true });
  const id = JSON.stringify([a.root, a.path]);
  const baseRev = wire.docs.files.get(id)!.rev;
  wire.docs.journals.set(id, { origin: "previous", seq: 3, text: "first draft", baseRev });
  fireEvent.click(await screen.findByRole("button", { name: "a.ts" }));
  await waitFor(() => expect(useDocuments.getState().find(a)?.recovery?.text).toBe("first draft"));
  if (action === "tab") act(() => void closeTargets([targetKey(documentTarget(a))]));
  else {
    fireEvent.contextMenu(screen.getByRole("button", { name: "a.ts" }));
    fireEvent.click(await screen.findByRole("menuitem", { name: "삭제" }));
  }
  const dialog = await screen.findByRole("dialog", { name: "저장하지 않은 파일" });
  const before = useDocuments.getState().find(a)!;
  await act(async () => {
    const other = await wire.docs.call("documents.take", { key: a, policy: { kind: "code" }, windowId: "other" });
    const leaseId = other.leaseId!;
    await wire.docs.call("documents.journal_drop", { key: a, leaseId, uptoSeq: 3, origin: "previous" });
    await wire.docs.call("documents.journal", { leaseId, seq: 4, text: "new draft", baseRev });
    await wire.docs.call("documents.release", { leaseId });
    wire.emit("documents.lease_lost", { key: a, leaseId: before.leaseId! });
    await useDocuments.getState().settled();
  });
  expect(useDocuments.getState().find(a)?.recovery?.text).toBe("new draft");
  await act(async () => {
    fireEvent.click(within(dialog).getByRole("button", { name: "복구본까지 버리기" }));
    await useDocuments.getState().settled();
  });
  expect(wire.requests("documents.journal_drop")).toHaveLength(0);
  expect(wire.docs.journals.get(id)?.text).toBe("new draft");
  expect(shown()).toEqual([documentTarget(a)]);
  expect(screen.queryByRole("dialog", { name: "파일 삭제" })).toBeNull();
});
