import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { TooltipProvider } from "../../../ui";
import { ProjectWire } from "../../projects/test-wire";
import { openPopout } from "../../terminal/popout";
import { task } from "../test-fixtures";
import { AgentActions } from "./AgentActions";

vi.mock("../../terminal/popout", () => ({ openPopout: vi.fn().mockResolvedValue(undefined) }));

test("a worktree change cancels the old confirmation but retains that folder's request", async () => {
  const wire = new ProjectWire();
  const menu = (path: string) => (
    <TooltipProvider>
      <RpcProvider client={wire.client}>
        <AgentActions task={{ ...task("a1", "idle"), worktreePath: path, workdir: path }} sessionAlive />
      </RpcProvider>
    </TooltipProvider>
  );
  const { rerender } = render(menu("/first"));
  const open = async (count: number) => {
    await userEvent.click(screen.getByRole("button", { name: "더 보기" }));
    await userEvent.click(await screen.findByRole("menuitem", { name: "작업 폴더 터미널" }));
    await waitFor(() => expect(wire.requests("terminal.create")).toHaveLength(count));
  };
  const check = async (count: number) => {
    const dialog = await screen.findByRole("dialog", { name: "터미널 열기 결과 확인" });
    expect(dialog).toHaveTextContent("/first");
    const confirm = screen.getByRole("button", { name: "새 요청으로 열기" });
    expect(confirm).toBeDisabled();
    await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(count));
    await act(async () => wire.reply("terminal.list", { items: [], rev: String(count) }));
    expect(confirm).toBeEnabled();
    return confirm;
  };
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  await open(1);
  const first = wire.request("terminal.create");
  await act(async () => wire.deliver({ type: "response", id: first.id, error: { code: "result_unknown" } }));
  await check(1);
  rerender(menu("/other"));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(openPopout).not.toHaveBeenCalled();
  await open(2);
  expect(wire.request("terminal.create", -1)).toMatchObject({ type: "request", params: { cwd: "/other" } });
  await act(async () => wire.reply("terminal.create", { id: "other" }));
  await waitFor(() => expect(openPopout).toHaveBeenCalledWith("terminal", "other"));
  rerender(menu("/first"));
  await open(3);
  expect(wire.request("terminal.create", -1)).toMatchObject({ type: "lookup", clientRequestId: first.clientRequestId });
  await act(async () => wire.fail("terminal.create"));
  await userEvent.click(await check(2));
  const fresh = wire.request("terminal.create", -1);
  expect(fresh).toMatchObject({ type: "request", params: first.params });
  expect(fresh.clientRequestId).not.toBe(first.clientRequestId);
  await act(async () => wire.reply("terminal.create", { id: "new" }));
  await waitFor(() => expect(openPopout).toHaveBeenCalledWith("terminal", "new"));
});
