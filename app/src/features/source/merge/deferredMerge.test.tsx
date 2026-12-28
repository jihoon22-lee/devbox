import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { expect, test, vi } from "vitest";
import { MergePanel } from "./MergePanel";
import { mergeKey, useMergeDrafts } from "./model";

const rpc = vi.hoisted(() => {
  let release!: () => void;
  const ready = new Promise<void>((resolve) => {
    release = resolve;
  });
  return { ready, release, started: false, apply: vi.fn(), call: vi.fn(), draws: vi.fn() };
});
vi.mock("../../../rpc/RpcProvider", () => ({ useRpc: () => rpc, useRpcSession: () => ({ state: "ready" }) }));
vi.mock("../../../rpc/query", () => ({
  useRpcQuery: () => ({ data: [{ path: "file" }], isLoading: false, refetch: vi.fn() }),
  useRpcMutation: () => ({ mutateAsync: rpc.apply, isPending: false }),
}));
vi.mock("./MergeView", async () => {
  if (rpc.started) await rpc.ready;
  return {
    MergeView: ({ resolution }: { resolution: string }) => {
      rpc.draws(resolution);
      return <pre aria-label="해결안 미리보기">{resolution}</pre>;
    },
  };
});

test("a slow conflict editor cannot apply an unseen preview or restore an older target", async () => {
  const first = { projectId: "first" };
  const current = { projectId: "second", worktreeId: "chosen" };
  const token = (target: typeof first) => ({ target, path: "file", identity: target.projectId });
  rpc.call.mockImplementation(async (_method, { target }) => ({
    base: "base",
    ours: "ours",
    theirs: "theirs",
    merged: target.projectId,
    token: token(target),
    textSupported: true,
  }));
  rpc.started = true;
  const view = render(<MergePanel target={first} />);
  const loaded = async (target: typeof first) =>
    waitFor(() =>
      expect(useMergeDrafts.getState().entries[mergeKey(target, "file")]?.preview?.token).toEqual(token(target)),
    );
  await loaded(first);
  const apply = () => screen.getByRole("button", { name: "해결안 적용" });
  expect(apply()).toBeDisabled();
  expect(screen.getByRole("button", { name: "내 것" })).toBeDisabled();
  fireEvent.click(apply());
  view.rerender(<MergePanel target={current} />);
  await loaded(current);
  const refresh = screen.getByRole("button", { name: "충돌 목록 새로고침" });
  refresh.focus();
  await act(async () => {
    rpc.release();
    await vi.dynamicImportSettled();
  });
  const preview = await screen.findByLabelText("해결안 미리보기");
  expect(preview).toBeVisible();
  expect(preview).toHaveTextContent("second");
  expect(rpc.draws).not.toHaveBeenCalledWith("first");
  expect(rpc.call).toHaveBeenCalledTimes(2);
  expect(refresh).toHaveFocus();
  expect(rpc.apply).not.toHaveBeenCalled();
  fireEvent.click(apply());
  await waitFor(() =>
    expect(rpc.apply).toHaveBeenCalledExactlyOnceWith({
      target: current,
      path: "file",
      token: token(current),
      resolution: "second",
    }),
  );
});
