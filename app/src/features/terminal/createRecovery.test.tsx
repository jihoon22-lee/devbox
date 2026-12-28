import { timeoutManager } from "@tanstack/react-query";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { StrictMode } from "react";
import { beforeEach, expect, test, vi } from "vitest";
import { RpcProvider } from "../../rpc/RpcProvider";
import { useLayout } from "../../shell/layout";
import { resetWorkbench } from "../../workbench/store";
import { ProjectDataProvider } from "../projects/ProjectData";
import { useCurrentProject } from "../projects/store";
import { ProjectWire, projects } from "../projects/test-wire";
import { SourceRoute } from "../source/SourceRoute";
import { BottomTerminal } from "./BottomTerminal";
import { useCreateRecovery } from "./CreateRecovery";
import { openNewTerminal } from "./newTerminal";
import { TerminalCommands } from "./TerminalCommands";
import type { Session } from "./useSessions";

vi.mock("./TerminalView", () => ({ TerminalView: ({ id }: { id: string }) => <p>터미널 {id}</p> }));

class Wire extends ProjectWire {
  daemon = "first";
  override deliver(message: unknown) {
    if (message && typeof message === "object" && "type" in message && message.type === "welcome")
      return super.deliver({ ...message, daemonId: this.daemon });
    super.deliver(message);
  }
  creates() {
    return this.requests("terminal.create");
  }
  async miss() {
    await act(async () =>
      this.deliver({ type: "response", id: this.request("terminal.create", -1).id, error: { code: "result_unknown" } }),
    );
  }
  async ready() {
    await waitFor(() => expect(this.client.state).toBe("ready"));
  }
  async reconnect(daemon = this.daemon) {
    this.daemon = daemon;
    await act(async () => this.connect());
    await this.ready();
  }
  async list(count: number, items: Session[] = [], nextAfterId?: string, rev = String(count)) {
    await waitFor(() => expect(this.requests("terminal.list")).toHaveLength(count));
    await act(async () => this.reply("terminal.list", { items, rev, nextAfterId }));
  }
}
const session = (id: string): Session => ({
  id,
  title: id,
  projectId: null,
  cwd: "/fixture",
  command: "bash",
  alive: true,
  kind: "shell",
  createdMs: 1,
});
beforeEach(() => {
  vi.spyOn(timeoutManager, "setInterval").mockReturnValue(0);
  resetWorkbench();
  localStorage.clear();
  useCurrentProject.getState().set(undefined);
  useLayout.setState({ restoreBottom: false });
});

const open = (at: "home" | { folder: string } = "home") => act(async () => void openNewTerminal({ at }));
const confirm = () => screen.getByRole("button", { name: "새 요청으로 열기" });
const press = async (name: string) => userEvent.click(await screen.findByRole("button", { name }));
async function lost() {
  const wire = new Wire();
  render(
    <RpcProvider client={wire.client}>
      <TerminalCommands />
    </RpcProvider>,
  );
  await wire.ready();
  await open();
  await waitFor(() => expect(wire.creates()).toHaveLength(1));
  await act(async () => wire.close());
  return wire;
}

test.each(["miss", "restart", "internal"])(
  "home needs a fresh list and an explicit new request after %s",
  async (mode) => {
    const wire = await lost();
    const first = wire.request("terminal.create");
    await wire.reconnect(mode === "restart" ? "other" : "first");
    await open();
    if (mode !== "restart") {
      expect(wire.creates()[1]).toMatchObject({ type: "lookup", clientRequestId: first.clientRequestId });
      if (mode === "internal") await act(async () => wire.fail("terminal.create"));
      else await wire.miss();
    }
    const dialog = await screen.findByRole("dialog", { name: "터미널 열기 결과 확인" });
    expect(confirm()).toBeDisabled();
    await wire.list(1, [], "more", "2");
    expect(confirm()).toBeDisabled();
    await wire.list(2, [session("이미 열린 셸")]);
    expect(dialog).toHaveTextContent("이미 열린 셸");
    expect(dialog).toHaveTextContent("홈");
    expect(dialog).toHaveTextContent("중복");
    expect(wire.creates()).toHaveLength(mode === "restart" ? 1 : 2);
    await userEvent.click(confirm());
    await waitFor(() => expect(wire.creates()).toHaveLength(mode === "restart" ? 2 : 3));
    const next = wire.request("terminal.create", -1);
    expect(next).toMatchObject({ type: "request", params: first.params });
    expect(next.clientRequestId).not.toBe(first.clientRequestId);
    await act(async () => wire.reply("terminal.create", session("new")));
  },
);

test("a refused read and a changed connection invalidate confirmation, cancelling retains the old ID", async () => {
  const wire = await lost();
  await wire.reconnect();
  await open();
  await wire.miss();
  await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(1));
  await act(async () => wire.fail("terminal.list"));
  expect(confirm()).toBeDisabled();
  await press("목록 다시 확인");
  await wire.list(2);
  expect(confirm()).toBeEnabled();
  await act(async () => wire.close());
  await wire.reconnect("new");
  expect(confirm()).toBeDisabled();
  await wire.list(3);
  expect(confirm()).toBeEnabled();
  await press("취소");
  expect(wire.creates()).toHaveLength(2);
  await open({ folder: "/other" });
  await act(async () => wire.fail("terminal.create"));
  await open();
  await wire.list(4);
  expect(confirm()).toBeEnabled();
  expect(wire.creates()).toHaveLength(3);
  await press("취소");
});

test.each(["cancelled", "request_capacity"])("a rejected lookup (%s) cannot release a lost creation", async (code) => {
  const wire = await lost();
  const first = wire.request("terminal.create");
  await wire.reconnect();
  await open();
  const lookup = wire.request("terminal.create", 1);
  expect(lookup).toMatchObject({ type: "lookup", clientRequestId: first.clientRequestId });
  await act(async () => wire.deliver({ type: "response", id: lookup.id, error: { code } }));
  await open();
  expect(wire.creates()[2]).toMatchObject({ type: "lookup", clientRequestId: first.clientRequestId });
  await act(async () => wire.reply("terminal.create", session("kept")));
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("losing the new result requires another list, and declining keeps the new ID for lookup", async () => {
  const wire = await lost();
  await wire.reconnect();
  await open();
  await wire.miss();
  await wire.list(1);
  await userEvent.click(confirm());
  const next = wire.request("terminal.create", 2);
  await wire.miss();
  expect(confirm()).toBeDisabled();
  await wire.list(2);
  await press("취소");
  await open();
  expect(wire.creates()[3]).toMatchObject({ type: "lookup", clientRequestId: next.clientRequestId });
  await act(async () => wire.reply("terminal.create", session("kept")));
});

test.each([false, true])("a second press cannot replace a pending create (remounted: %s)", async (remount) => {
  const wire = new Wire();
  let create!: ReturnType<typeof useCreateRecovery>["create"];
  function Harness() {
    const recovery = useCreateRecovery();
    create = recovery.create;
    return recovery.dialog;
  }
  const view = (key: string) => (
    <RpcProvider client={wire.client}>
      <Harness key={key} />
    </RpcProvider>
  );
  const { rerender } = render(view("first"));
  await wire.ready();
  const original = { projectId: null, cwd: "/first", title: null, command: null, attachZellij: null };
  const other = { ...original, cwd: "/other" };
  let pending!: Promise<Session>;
  await act(async () => {
    pending = create(original);
    await expect(create(other)).rejects.toMatchObject({ code: "cancelled" });
  });
  expect(wire.creates()).toHaveLength(1);
  const first = wire.request("terminal.create");
  if (remount) {
    rerender(view("again"));
    await expect(create(original)).rejects.toMatchObject({ code: "cancelled" });
    const lost = expect(pending).rejects.toMatchObject({ code: "result_unknown" });
    await wire.miss();
    await lost;
    expect(screen.queryByRole("dialog")).toBeNull();
    await act(async () => {
      pending = create(original);
    });
    expect(wire.creates()[1]).toMatchObject({ type: "lookup", clientRequestId: first.clientRequestId });
  }
  original.cwd = "/changed";
  await wire.miss();
  expect(await screen.findByRole("dialog")).toHaveTextContent("/first");
  await wire.list(1);
  await expect(create(other)).rejects.toMatchObject({ code: "cancelled" });
  expect(wire.creates()).toHaveLength(remount ? 2 : 1);
  await userEvent.click(confirm());
  expect(wire.creates().at(-1)).toMatchObject({ type: "request", params: first.params });
  await act(async () => wire.reply("terminal.create", session("created")));
  await expect(pending).resolves.toMatchObject({ id: "created" });
});

test.each(["first", "other"])("source keeps each folder's lost request after reconnecting to %s", async (daemon) => {
  const wire = new Wire();
  const firstFolder = daemon === "first" ? "A" : "하단";
  useCurrentProject.getState().set("a");
  render(
    <RpcProvider client={wire.client}>
      <ProjectDataProvider>
        <SourceRoute />
      </ProjectDataProvider>
    </RpcProvider>,
  );
  const tree = async (count: number) => {
    await waitFor(() => expect(wire.requests("projects.list")).toHaveLength(count));
    await act(async () => wire.reply("projects.list", { items: projects, rev: String(count) }));
    await waitFor(() => expect(wire.requests("files.tree")).toHaveLength(count));
    const entries = [firstFolder, "B"].map((name) => ({
      key: { root: "project:a", path: name },
      name,
      kind: "directory",
    }));
    await act(async () => wire.reply("files.tree", { entries, nextCursor: null }));
  };
  const folder = async (name: string) => {
    await waitFor(() => expect(screen.getByRole("button", { name: "새 파일" })).toBeEnabled());
    fireEvent.contextMenu(await screen.findByRole("button", { name }));
    fireEvent.click(await screen.findByRole("menuitem", { name: "터미널에서 열기" }));
  };
  await tree(1);
  await folder(firstFolder);
  await waitFor(() => expect(wire.creates()).toHaveLength(1));
  const first = wire.request("terminal.create");
  expect(first.params).toMatchObject({ projectId: "a", cwd: `/fixture/devbox/${firstFolder}` });
  await act(async () => wire.close());
  await wire.reconnect(daemon);
  await tree(2);
  await folder("B");
  await waitFor(() => expect(wire.creates()).toHaveLength(2));
  expect(wire.creates()[1]).toMatchObject({ type: "request", params: { cwd: "/fixture/devbox/B" } });
  await act(async () => wire.reply("terminal.create", session("b")));
  await folder(firstFolder);
  if (daemon === "first") {
    await waitFor(() => expect(wire.creates()).toHaveLength(3));
    expect(wire.creates()[2]).toMatchObject({ type: "lookup", clientRequestId: first.clientRequestId });
    await wire.miss();
  }
  const dialog = await screen.findByRole("dialog", { name: "터미널 열기 결과 확인" });
  expect(dialog).toHaveTextContent(`/fixture/devbox/${firstFolder}`);
  expect(confirm()).toBeDisabled();
  await wire.list(1);
  expect(wire.creates()).toHaveLength(daemon === "first" ? 3 : 2);
  await userEvent.click(confirm());
  await waitFor(() => expect(wire.creates()).toHaveLength(daemon === "first" ? 4 : 3));
  const fresh = wire.request("terminal.create", -1);
  expect(fresh).toMatchObject({ type: "request", params: first.params });
  expect(fresh.clientRequestId).not.toBe(first.clientRequestId);
  await act(async () => wire.reply("terminal.create", session("a")));
});

test("a bottom shell keeps the lost request across a project switch and waits for confirmation", async () => {
  const wire = new Wire();
  render(
    <RpcProvider client={wire.client}>
      <StrictMode>
        <BottomTerminal />
      </StrictMode>
    </RpcProvider>,
  );
  await wire.list(1);
  await waitFor(() => expect(wire.creates()).toHaveLength(1));
  const first = wire.request("terminal.create");
  await act(async () => wire.close());
  await screen.findByRole("alert");
  await act(async () => useCurrentProject.getState().set("other"));
  localStorage.setItem("devbox.bottomTerminal.project:other", "existing");
  await wire.reconnect();
  await wire.list(2, [session("existing")]);
  await screen.findByText("터미널 existing");
  await act(async () => useCurrentProject.getState().set(undefined));
  // StrictMode can cancel the first read on remount.
  await waitFor(() => expect(wire.requests("terminal.list").length).toBeGreaterThan(2));
  const reads = wire.requests("terminal.list").length;
  await wire.list(reads);
  await screen.findByRole("alert");
  expect(wire.creates()).toHaveLength(1);
  await press("다시 시도");
  await waitFor(() => expect(wire.creates()).toHaveLength(2));
  expect(wire.creates()[1]).toMatchObject({ type: "lookup", clientRequestId: first.clientRequestId });
  await wire.miss();
  await screen.findByRole("dialog", { name: "하단 터미널 열기 결과 확인" });
  // The shared list is also invalidated. Its answer cannot substitute for the recovery read.
  await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(reads + 2));
  await act(async () =>
    wire.deliver({
      type: "response",
      id: wire.request("terminal.list", reads).id,
      result: { rev: String(reads + 1), items: [] },
    }),
  );
  expect(confirm()).toBeDisabled();
  await wire.list(reads + 2);
  expect(wire.creates()).toHaveLength(2);
  await userEvent.click(confirm());
  await waitFor(() => expect(wire.creates()).toHaveLength(3));
  expect(wire.creates()[2]).toMatchObject({ type: "request", params: first.params });
  expect(wire.creates()[2]?.clientRequestId).not.toBe(first.clientRequestId);
  await act(async () => wire.reply("terminal.create", session("new")));
  await wire.list(reads + 3, [session("new")]);
  expect(await screen.findByText("터미널 new")).toBeVisible();
});
