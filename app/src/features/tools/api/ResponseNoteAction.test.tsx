import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, it, vi } from "vitest";
import { type RpcClient, RpcError } from "../../../rpc/client";
import type { ResponseNoteAppended, ResponseNoteSelection } from "../../../rpc/gen/rpc";
import { ApiBackendProvider, SendFailure } from "./backend";
import { ResponseNoteAction } from "./ResponseNoteAction";
import { rpcBackend } from "./rpcBackend";
import { FakeBackend } from "./test-backend";

afterEach(cleanup);
it.each(["restart", "expiry", "clock rollback"])(
  "a response target lookup never crosses a daemon or the first request deadline (%s)",
  async (reason) => {
    const call = vi.fn().mockRejectedValue(new RpcError("connection_lost"));
    const client = { daemonId: "first", call };
    const user = userEvent.setup();
    const clock = vi.spyOn(Date, "now");
    const now = Date.now();
    try {
      clock.mockReturnValue(now);
      render(
        <ApiBackendProvider backend={rpcBackend(client as unknown as RpcClient)}>
          <ResponseNoteAction historyId="original-history" ownerKey="p" />
        </ApiBackendProvider>,
      );
      await user.click(screen.getByRole("button", { name: "노트에 붙이기" }));
      const append = () => screen.getByRole("button", { name: "붙이기" });
      await user.click(append());
      const id = call.mock.calls[0]![2].clientRequestId;
      clock.mockReturnValue(now + 599_999);
      await user.click(append());
      expect(call).toHaveBeenLastCalledWith(
        "notes.select_response_target",
        { target: { kind: "daily" } },
        { clientRequestId: id, retryOnly: true },
      );
      if (reason === "restart") client.daemonId = "second";
      else clock.mockReturnValue(reason === "expiry" ? now + 600_000 : now - 1);
      await user.click(append());
      expect(call).toHaveBeenCalledTimes(2);
      expect(append()).toBeDisabled();
      await user.click(screen.getByRole("button", { name: "대상 다시 선택" }));
      expect(call).toHaveBeenCalledTimes(2);
      await user.click(append());
      expect(call.mock.calls[2]![2]).toEqual({ clientRequestId: expect.any(String) });
      expect(call.mock.calls[2]![2].clientRequestId).not.toBe(id);
    } finally {
      clock.mockRestore();
    }
  },
);
const done = (operationId = "op"): ResponseNoteAppended => ({
  path: "chosen.md",
  operationId,
  rev: { hash: "x", size: 1, mtimeNs: "1", ino: "1" },
});
function mount(backend: FakeBackend, historyId: string | null = "original-history", ownerKey = "project-a") {
  return render(
    <ApiBackendProvider backend={backend}>
      <ResponseNoteAction historyId={historyId} ownerKey={ownerKey} />
    </ApiBackendProvider>,
  );
}

it("appends the original history identity to the daily target without submitting renderer response text", async () => {
  const backend = new FakeBackend();
  const user = userEvent.setup();
  mount(backend);
  await user.click(screen.getByRole("button", { name: "노트에 붙이기" }));
  await user.click(screen.getByRole("button", { name: "붙이기" }));
  await screen.findByText("chosen.md에 붙였습니다.");
  expect(backend.selectResponseTarget).toHaveBeenCalledWith(
    { kind: "daily" },
    expect.objectContaining({ requestId: expect.any(String) }),
    false,
  );
  expect(backend.appendResponse).toHaveBeenCalledTimes(1);
  expect(backend.appendResponse.mock.calls[0]![0]).toEqual({
    historyId: "original-history",
    selection: "a".repeat(32),
    operationId: expect.stringMatching(/^[a-f0-9]{32}$/),
  });
  expect(backend.noteTargets).not.toHaveBeenCalled();
});

it("selects an existing note and retries the same uncertain intent without another selection or duplicate click", async () => {
  const backend = new FakeBackend();
  const user = userEvent.setup();
  let reject!: (e: Error) => void;
  backend.appendResponse.mockImplementationOnce(
    () =>
      new Promise((_resolve, no) => {
        reject = no;
      }),
  );
  mount(backend);
  await user.click(screen.getByRole("button", { name: "노트에 붙이기" }));
  await user.selectOptions(screen.getByLabelText("붙일 곳"), "existing");
  await screen.findByRole("option", { name: "고른 노트 · chosen.md" });
  await user.selectOptions(screen.getByLabelText("노트"), "chosen.md");
  await user.dblClick(screen.getByRole("button", { name: "붙이기" }));
  expect(backend.appendResponse).toHaveBeenCalledTimes(1);
  await act(async () => reject(new SendFailure("notes.append_uncertain")));
  await screen.findByRole("alert");
  await user.click(screen.getByRole("button", { name: "같은 작업 다시 확인" }));
  await screen.findByText("chosen.md에 붙였습니다.");
  expect(backend.selectResponseTarget).toHaveBeenCalledTimes(1);
  expect(backend.selectResponseTarget).toHaveBeenCalledWith(
    { kind: "existing", path: "chosen.md" },
    expect.objectContaining({ requestId: expect.any(String) }),
    false,
  );
  expect(backend.appendResponse.mock.calls[1]![0]).toEqual(backend.appendResponse.mock.calls[0]![0]);
  expect(backend.noteTargets).toHaveBeenCalledTimes(1);
  await user.click(screen.getByRole("button", { name: "노트에 붙이기" }));
  await user.click(screen.getByRole("button", { name: "붙이기" }));
  await waitFor(() => expect(backend.appendResponse).toHaveBeenCalledTimes(3));
  expect(backend.appendResponse.mock.calls[2]![0].operationId).not.toBe(
    backend.appendResponse.mock.calls[0]![0].operationId,
  );
});

it("a late target lookup from an old response or root cannot submit an append", async () => {
  const backend = new FakeBackend();
  let resolve!: (selection: ResponseNoteSelection) => void;
  backend.selectResponseTarget.mockImplementationOnce(
    () =>
      new Promise((yes) => {
        resolve = yes;
      }),
  );
  const user = userEvent.setup();
  const view = mount(backend);
  await user.click(screen.getByRole("button", { name: "노트에 붙이기" }));
  await user.click(screen.getByRole("button", { name: "붙이기" }));
  view.rerender(
    <ApiBackendProvider backend={backend}>
      <ResponseNoteAction historyId="new-history" ownerKey="project-b" />
    </ApiBackendProvider>,
  );
  await act(async () => resolve({ selection: "old", path: "old.md", target: { kind: "daily" } }));
  expect(backend.appendResponse).not.toHaveBeenCalled();
  expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
});

it("late success does not replace the new response state and a missing history disables export", async () => {
  const backend = new FakeBackend();
  let resolve!: (result: ResponseNoteAppended) => void;
  backend.appendResponse.mockImplementationOnce(
    () =>
      new Promise((yes) => {
        resolve = yes;
      }),
  );
  const user = userEvent.setup();
  const view = mount(backend);
  await user.click(screen.getByRole("button", { name: "노트에 붙이기" }));
  await user.click(screen.getByRole("button", { name: "붙이기" }));
  view.rerender(
    <ApiBackendProvider backend={backend}>
      <ResponseNoteAction historyId="new" ownerKey="project-b" />
    </ApiBackendProvider>,
  );
  await act(async () => resolve(done()));
  expect(screen.queryByText("chosen.md에 붙였습니다.")).not.toBeInTheDocument();
  view.rerender(
    <ApiBackendProvider backend={backend}>
      <ResponseNoteAction historyId={null} ownerKey="project-b" />
    </ApiBackendProvider>,
  );
  expect(screen.queryByRole("button", { name: "노트에 붙이기" })).not.toBeInTheDocument();
});

it("an operation mismatch lets the user reselect the target instead of repeating the same intent", async () => {
  const backend = new FakeBackend();
  const user = userEvent.setup();
  backend.appendResponse.mockRejectedValueOnce(new SendFailure("notes.append_operation_mismatch"));
  mount(backend);
  await user.click(screen.getByRole("button", { name: "노트에 붙이기" }));
  await user.click(screen.getByRole("button", { name: "붙이기" }));
  await screen.findByRole("alert");
  expect(screen.getByLabelText("붙일 곳")).toBeDisabled();
  await user.click(screen.getByRole("button", { name: "대상 다시 선택" }));
  expect(screen.getByLabelText("붙일 곳")).toBeEnabled();
  await user.click(screen.getByRole("button", { name: "붙이기" }));
  await screen.findByText("chosen.md에 붙였습니다.");
  expect(backend.selectResponseTarget).toHaveBeenCalledTimes(2);
  expect(backend.appendResponse.mock.calls[1]![0].operationId).not.toBe(
    backend.appendResponse.mock.calls[0]![0].operationId,
  );
});

it("retries an uncertain selection with the same reservation ID but retries a refusal with a new one", async () => {
  const backend = new FakeBackend();
  const user = userEvent.setup();
  const ids: string[] = [];
  backend.selectResponseTarget.mockImplementation(async (target, attempt) => {
    ids.push(attempt.requestId);
    if (ids.length === 1) throw new SendFailure("connection_lost");
    if (ids.length === 2) throw new SendFailure("notes.busy");
    return { target, path: "chosen.md", selection: "chosen-token" };
  });
  mount(backend);
  await user.click(screen.getByRole("button", { name: "노트에 붙이기" }));
  for (let i = 0; i < 3; i++) {
    await user.click(screen.getByRole("button", { name: "붙이기" }));
    if (i < 2) await screen.findByRole("alert");
  }
  await screen.findByText("chosen.md에 붙였습니다.");
  expect(ids[0]).toBeTruthy();
  expect(ids[1]).toBe(ids[0]);
  expect(ids[2]).not.toBe(ids[1]);
});

it.each(["before", "after"])("a page request begun %s a lost selection cannot remove the recheck", async (order) => {
  const backend = new FakeBackend();
  const user = userEvent.setup();
  let reject!: (error: Error) => void;
  backend.noteTargets
    .mockResolvedValueOnce({
      rev: "1",
      items: [{ path: "chosen.md", title: "고른 노트", dir: false }],
      nextCursor: "more",
      truncated: false,
      incomplete: false,
    })
    .mockImplementationOnce(
      () =>
        new Promise((_, fail) => {
          reject = fail;
        }),
    );
  backend.selectResponseTarget.mockRejectedValueOnce(new SendFailure("result_unknown"));
  mount(backend);
  await user.click(screen.getByRole("button", { name: "노트에 붙이기" }));
  await user.selectOptions(screen.getByLabelText("붙일 곳"), "existing");
  await screen.findByRole("option", { name: /chosen.md/ });
  await user.selectOptions(screen.getByLabelText("노트"), "chosen.md");
  const more = () => screen.getByRole("button", { name: "더 불러오기" });
  const append = () => screen.getByRole("button", { name: "붙이기" });
  if (order === "before") await user.click(more());
  await user.click(append());
  expect(append()).toBeDisabled();
  if (order === "after") await user.click(more());
  await act(async () => reject(new SendFailure("internal")));
  expect(append()).toBeDisabled();
  await user.click(append());
  expect(backend.selectResponseTarget).toHaveBeenCalledOnce();
  expect(backend.appendResponse).not.toHaveBeenCalled();
  await user.click(screen.getByRole("button", { name: "대상 다시 선택" }));
  expect(append()).toBeEnabled();
  await user.click(append());
  expect(backend.appendResponse).toHaveBeenCalledOnce();
});

it.each(["result_unknown", "request_capacity", "cancelled"])(
  "a %s selection lookup requires explicit reselection before the response can be appended",
  async (code) => {
    const backend = new FakeBackend();
    const user = userEvent.setup();
    backend.selectResponseTarget
      .mockRejectedValueOnce(new SendFailure("connection_lost"))
      .mockRejectedValueOnce(new SendFailure(code));
    mount(backend);
    await user.click(screen.getByRole("button", { name: "노트에 붙이기" }));
    const append = () => screen.getByRole("button", { name: "붙이기" });
    await user.click(append());
    await screen.findByRole("alert");
    const first = backend.selectResponseTarget.mock.calls[0]![1];
    await user.click(append());
    expect(backend.selectResponseTarget).toHaveBeenLastCalledWith({ kind: "daily" }, first, true);
    expect(backend.appendResponse).not.toHaveBeenCalled();
    expect(append()).toBeDisabled();
    await user.click(screen.getByRole("button", { name: "대상 다시 선택" }));
    await user.click(append());
    expect(backend.selectResponseTarget.mock.calls[2]![1].requestId).not.toBe(first.requestId);
    expect(backend.appendResponse).toHaveBeenCalledOnce();
  },
);
