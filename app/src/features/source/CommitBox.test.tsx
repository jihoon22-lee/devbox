import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import { RpcError } from "../../rpc/client";
import type { SourceTarget } from "../../rpc/gen/rpc";
import { RpcProvider } from "../../rpc/RpcProvider";
import { NotesWire } from "../notes/test-wire";
import { ChangesList } from "./ChangesList";
import { CommitBox } from "./CommitBox";
import { retryUncertain, useSourceGit } from "./gitState";

const state = { branch: "main", headOid: "head", upstream: null, upstreamOid: null };
afterEach(() => {
  cleanup();
  useSourceGit.setState({ entries: {}, confirmation: undefined });
});
// Kept drafts outlive a test, so every test names its own project.
function show(target: SourceTarget) {
  const wire = new NotesWire();
  wire.handlers["git.status"] = () => ({
    expect: { state, indexHash: "index", worktreeHash: "work" },
    files: [],
    warnings: [],
    summary: {
      branch: "main",
      ahead: 0,
      behind: 0,
      staged: 1,
      unstaged: 0,
      untracked: 0,
      conflicted: [],
      clean: false,
    },
  });
  wire.handlers["git.commit"] = () => ({});
  // Leaving a section removes the box only: the app keeps its connection.
  const box = (next: SourceTarget | null) => (
    <RpcProvider client={wire.client}>
      {next && <ChangesList target={next} onSelect={() => {}} />}
      {next && <CommitBox target={next} />}
    </RpcProvider>
  );
  const view = render(box(target));
  return {
    wire,
    leave: () => view.rerender(box(null)),
    open: (next: SourceTarget) => view.rerender(box(next)),
  };
}
const message = () => screen.getByRole("textbox", { name: "커밋 메시지" });
const amend = () => screen.getByRole("checkbox", { name: "마지막 커밋 수정(amend)" });
const push = () => screen.getByRole("checkbox", { name: "커밋 후 push 확인" });
function write(text: string) {
  fireEvent.change(message(), { target: { value: text } });
}
function expectBox(text: string, amended: boolean, pushed: boolean) {
  expect(message()).toHaveValue(text);
  expect(amend()).toHaveProperty("checked", amended);
  expect(push()).toHaveProperty("checked", pushed);
}
async function commit() {
  await waitFor(() => expect(screen.getByRole("button", { name: "커밋" })).toBeEnabled());
  fireEvent.click(screen.getByRole("button", { name: "커밋" }));
}
/** Holds the answer to the commit until the test gives it. */
function hold(wire: NotesWire) {
  let answer: () => void = () => {};
  wire.handlers["git.commit"] = () =>
    new Promise((resolve) => {
      answer = () => resolve({});
    });
  return () => answer();
}

test("the message and both choices stay with their project across sections and projects", () => {
  const target = { projectId: "kept" };
  const view = show(target);
  write("written");
  fireEvent.click(amend());
  fireEvent.click(push());
  view.leave();
  view.open(target);
  expectBox("written", true, true);
  view.open({ projectId: "kept-other" });
  expectBox("", false, false);
  view.open(target);
  expectBox("written", true, true);
});

test("a failed commit keeps the message and both choices", async () => {
  const view = show({ projectId: "failed" });
  view.wire.handlers["git.commit"] = () => {
    throw new RpcError("git.state_changed", { current: state });
  };
  write("written");
  fireEvent.click(amend());
  fireEvent.click(push());
  await commit();
  await waitFor(() => expect(useSourceGit.getState().entries['["failed",null]']?.error).toBeTruthy());
  expectBox("written", true, true);
});

test("a commit that succeeds after the box is gone empties the message and switches amend off", async () => {
  const target = { projectId: "gone" };
  const view = show(target);
  const answer = hold(view.wire);
  write("written");
  fireEvent.click(amend());
  await commit();
  await waitFor(() => expect(view.wire.requests("git.commit")).toHaveLength(1));
  view.leave();
  view.open(target);
  expectBox("written", true, false);
  view.leave();
  answer();
  await waitFor(() => expect(useSourceGit.getState().entries['["gone",null]']?.committed).toBe(true));
  view.open(target);
  expectBox("", false, false);
});

test("what was typed while the commit ran stays, with its amend choice", async () => {
  const view = show({ projectId: "typed" });
  const answer = hold(view.wire);
  write("first");
  fireEvent.click(amend());
  await commit();
  await waitFor(() => expect(view.wire.requests("git.commit")).toHaveLength(1));
  write("second");
  answer();
  await screen.findByText("커밋을 완료했습니다.");
  expectBox("second", true, false);
});

test("a commit that is not sent keeps the message, also after an earlier successful one", async () => {
  const view = show({ projectId: "offline" });
  write("first");
  await commit();
  await waitFor(() => expect(message()).toHaveValue(""));
  write("second");
  await waitFor(() => expect(screen.getByRole("button", { name: "커밋" })).toBeEnabled());
  view.wire.close();
  fireEvent.click(screen.getByRole("button", { name: "커밋" }));
  await screen.findByText("데몬에 다시 연결한 뒤 실행하세요.");
  expect(message()).toHaveValue("second");
});

test("a successful commit keeps the push choice", async () => {
  show({ projectId: "pushed" });
  write("written");
  fireEvent.click(amend());
  fireEvent.click(push());
  await commit();
  await screen.findByText("커밋을 완료했습니다.");
  expectBox("", false, true);
});

test("a commit confirmed by sending it again empties the message and switches amend off", async () => {
  const target = { projectId: "resent" };
  const view = show(target);
  let attempts = 0;
  view.wire.handlers["git.commit"] = () => {
    if (++attempts === 1) view.wire.close();
    return {};
  };
  write("written");
  fireEvent.click(amend());
  await commit();
  await waitFor(() => expect(useSourceGit.getState().entries['["resent",null]']?.uncertain).toBeTruthy());
  expectBox("written", true, false);
  view.wire.connect();
  await waitFor(() => expect(view.wire.client.state).toBe("ready"));
  await act(() => retryUncertain(view.wire.client, target));
  expect(view.wire.requests("git.commit")).toHaveLength(2);
  expectBox("", false, false);
});

test("a press while the status is read again is not dropped: it commits what is shown", async () => {
  const view = show({ projectId: "reading" });
  write("written");
  await waitFor(() => expect(screen.getByRole("button", { name: "커밋" })).toBeEnabled());
  view.wire.handlers["git.status"] = () => new Promise(() => {});
  // The list beside the box reads the same status: its refresh is one of the ways a new reading starts.
  fireEvent.click(screen.getByRole("button", { name: "변경 목록 새로고침" }));
  await waitFor(() => expect(view.wire.requests("git.status")).toHaveLength(2));
  fireEvent.keyDown(message(), { key: "Enter", ctrlKey: true });
  await waitFor(() => expect(view.wire.requests("git.commit")).toHaveLength(1));
  expect(view.wire.requests("git.commit")[0]).toMatchObject({ message: "written", expect: { indexHash: "index" } });
});
