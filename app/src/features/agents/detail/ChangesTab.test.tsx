import { invoke } from "@tauri-apps/api/core";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { ProjectWire } from "../../projects/test-wire";
import { ChangesTab } from "./ChangesTab";
import { useDrafts } from "./drafts";
import { useSeen } from "./seen";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(() => Promise.resolve()) }));

const changes = {
  base: "main",
  ahead: 1,
  behind: 2,
  headOid: "h",
  baseOid: "b",
  files: [
    { path: "new.txt", oldPath: "old.txt", status: "renamed", added: 1, removed: 1 },
    { path: "next.txt", oldPath: null, status: "modified", added: 1, removed: 0 },
  ],
};
const patch = {
  patch: "diff --git a/old.txt b/new.txt\n--- a/old.txt\n+++ b/new.txt\n@@ -1 +1 @@\n-old text\n+new text\n",
  truncated: false,
};
beforeEach(() => {
  vi.stubGlobal("crypto", webcrypto);
  useDrafts.setState({ text: {} });
  useSeen.setState({ entries: {} });
});
afterEach(() => vi.unstubAllGlobals());
test("late file patches never replace current selection, quotes append to live draft, seen moves to next file", async () => {
  const wire = new ProjectWire();
  const focus = vi.fn();
  render(
    <RpcProvider client={wire.client}>
      <ChangesTab agentId="a" onQuote={focus} />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.changes")).toHaveLength(1));
  await act(async () => wire.reply("agents.changes", changes));
  await waitFor(() => expect(wire.requests("agents.patch")).toHaveLength(1));
  fireEvent.click(screen.getByRole("button", { name: /M next.txt/ }));
  await waitFor(() => expect(wire.requests("agents.patch")).toHaveLength(2));
  await act(async () => wire.deliver({ type: "response", id: wire.request("agents.patch", 0).id, result: patch }));
  expect(screen.queryByText("old text")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: /R old.txt → new.txt/ }));
  await waitFor(() => expect(wire.requests("agents.patch")).toHaveLength(3));
  await act(async () => wire.reply("agents.patch", patch));
  await screen.findByText("old text");
  expect(screen.getByRole("region", { name: "변경 검토" })).toBeVisible();
  expect(screen.queryByRole("button", { name: /스테이징|커밋|버리기/ })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "변경 전 1줄" }));
  act(() => useDrafts.getState().set("a", "방금 쓴 지시"));
  fireEvent.click(screen.getByRole("button", { name: "지시에 인용" }));
  expect(useDrafts.getState().text.a).toBe("방금 쓴 지시\n`old.txt` L1 (변경 전):\n```\nold text\n```\n");
  expect(focus).toHaveBeenCalledOnce();
  await waitFor(() => expect(screen.getByRole("button", { name: /^검토 완료/ })).toBeEnabled());
  fireEvent.click(screen.getByRole("button", { name: /^검토 완료/ }));
  expect(useSeen.getState().entries['["a","new.txt"]']).toMatch(/^sha256:[a-f0-9]{64}$/);
  expect(screen.getByRole("button", { name: /M next.txt/ })).toHaveAttribute("aria-current", "true");
  expect(screen.queryByRole("button", { name: "지시에 인용" })).toBeNull();
});

import { webcrypto } from "node:crypto";

test("closed historical patches keep citations read-only and never use live Git fallback", async () => {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <ChangesTab agentId="closed" closed />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.changes")).toHaveLength(1));
  expect(wire.requests("git.status")).toHaveLength(0);
  await act(async () => wire.reply("agents.changes", { ...changes, files: [changes.files[0]] }));
  await waitFor(() => expect(wire.requests("agents.patch")).toHaveLength(1));
  await act(async () => wire.reply("agents.patch", patch));
  await screen.findByText(/종료할 때 확인한 기록/);
  fireEvent.click(await screen.findByRole("button", { name: "변경 전 1줄" }));
  expect(screen.queryByRole("button", { name: "지시에 인용" })).toBeNull();
  expect(screen.queryByRole("button", { name: /스테이징|커밋|버리기/ })).toBeNull();
  expect(wire.requests("git.diff")).toHaveLength(0);
  expect(wire.requests("git.status")).toHaveLength(0);
});

test("tauri worktree changes offer VS Code open button only for non-deleted safe paths", async () => {
  vi.mocked(invoke).mockClear();
  Object.defineProperty(window, "__TAURI_INTERNALS__", { value: {}, configurable: true });
  try {
    const wire = new ProjectWire();
    render(
      <RpcProvider client={wire.client}>
        <ChangesTab agentId="a" worktreePath="/home/user/wt-1" />
      </RpcProvider>,
    );
    await waitFor(() => expect(wire.requests("agents.changes")).toHaveLength(1));
    await act(async () =>
      wire.reply("agents.changes", {
        ...changes,
        files: [
          { path: "src/app.ts", oldPath: null, status: "modified", added: 1, removed: 0 },
          { path: "gone.ts", oldPath: null, status: "deleted", added: 0, removed: 2 },
          { path: "../escape.ts", oldPath: null, status: "modified", added: 1, removed: 0 },
        ],
      }),
    );
    const openBtn = await screen.findByRole("button", { name: "VS Code로 파일 열기" });
    fireEvent.click(openBtn);
    expect(invoke).toHaveBeenCalledWith("open_file_location", {
      editor: "vscode",
      path: "/home/user/wt-1/src/app.ts",
      line: 1,
      column: 1,
    });
    fireEvent.click(screen.getByRole("button", { name: /D gone.ts/ }));
    expect(screen.queryByRole("button", { name: "VS Code로 파일 열기" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: /M \.\.\/escape\.ts/ }));
    expect(screen.queryByRole("button", { name: "VS Code로 파일 열기" })).toBeNull();
  } finally {
    delete (window as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__;
  }
});
