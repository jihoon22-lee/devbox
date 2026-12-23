import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { RpcProvider } from "../../rpc/RpcProvider";
import { TooltipProvider } from "../../ui";
import { ProjectWire, projects } from "../projects/test-wire";
import { SessionList } from "./SessionList";
import { type Session, useSessions } from "./useSessions";

const shell: Session = {
  id: "s1",
  projectId: "a",
  title: "빌드",
  cwd: "/fixture/start",
  currentPath: "/fixture/now",
  command: "bash",
  kind: "shell",
  origin: "direct",
  alive: true,
  createdMs: 1,
};

/** The list as the page feeds it, so that reading it again is visible on the wire. */
function Harness() {
  const sessions = useSessions();
  return (
    <SessionList
      sessions={sessions.items}
      loading={sessions.isPending}
      failed={sessions.isError}
      disabled={false}
      scope={{ kind: "all" }}
      onRetry={vi.fn()}
      onOpen={vi.fn()}
      onNew={vi.fn()}
      onEnded={vi.fn()}
    />
  );
}

async function openMenu(session: Session, list: "answered" | "waiting" = "answered") {
  const wire = new ProjectWire();
  render(
    <TooltipProvider>
      <RpcProvider client={wire.client}>
        <Harness />
      </RpcProvider>
    </TooltipProvider>,
  );
  await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(1));
  wire.reply("terminal.list", { rev: "1", items: [session] });
  await waitFor(() => expect(wire.requests("projects.list")).toHaveLength(1));
  if (list === "answered") wire.reply("projects.list", { rev: "1", items: projects });
  await userEvent.click(await screen.findByRole("button", { name: `${session.title} 메뉴` }));
  await screen.findByRole("menu");
  return wire;
}

async function openDialog(session: Session) {
  const wire = await openMenu(session);
  await userEvent.click(screen.getByRole("menuitem", { name: "프로젝트 연결 바꾸기…" }));
  const dialog = await screen.findByRole("dialog", { name: "프로젝트 연결 바꾸기" });
  await within(dialog).findByRole("radio", { name: "family" });
  return { wire, dialog };
}

const fail = (wire: ProjectWire, error: { code: string; detail?: unknown }) =>
  wire.deliver({ type: "response", id: wire.request("terminal.set_project", -1).id, error });

test("a shell a start configuration opened shows that its link is fixed", async () => {
  await openMenu({ ...shell, origin: "launch" });
  expect(screen.getByRole("menuitem", { name: "시작 구성이 연 터미널(연결 고정)" })).toHaveAttribute(
    "aria-disabled",
    "true",
  );
  expect(screen.queryByRole("menuitem", { name: "프로젝트 연결 바꾸기…" })).not.toBeInTheDocument();
});

test("an agent terminal offers nothing about the link", async () => {
  await openMenu({ ...shell, kind: "agent", origin: undefined });
  expect(screen.queryByRole("menuitem", { name: /프로젝트 연결|연결 고정/ })).not.toBeInTheDocument();
});

test("sends what it saw, closes and reads the list again", async () => {
  const { wire, dialog } = await openDialog(shell);
  expect(dialog).toHaveTextContent("빌드");
  expect(dialog).toHaveTextContent("/fixture/now");
  expect(dialog).toHaveTextContent("지금 연결devbox");
  expect(dialog).toHaveTextContent("실행 중인 명령과 폴더는 그대로입니다.");
  expect(dialog).not.toHaveTextContent("연 방법을 알 수 없는 터미널입니다.");
  const submit = within(dialog).getByRole("button", { name: "프로젝트 연결 바꾸기" });
  expect(submit).toBeDisabled();
  expect(within(dialog).getByRole("radio", { name: "devbox" })).toBeDisabled();
  await userEvent.click(within(dialog).getByRole("radio", { name: "family" }));
  await userEvent.click(submit);
  await waitFor(() => expect(wire.requests("terminal.set_project")).toHaveLength(1));
  expect(wire.request("terminal.set_project").params).toEqual({
    id: "s1",
    projectId: "b",
    expect: { projectId: "a" },
    confirmed: false,
  });
  const reads = wire.requests("terminal.list").length;
  wire.reply("terminal.set_project", { rev: "2" });
  await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
  await waitFor(() => expect(wire.requests("terminal.list").length).toBeGreaterThan(reads));
});

test("a shell of unknown origin is confirmed only after the warning", async () => {
  const { wire, dialog } = await openDialog({ ...shell, origin: undefined });
  expect(dialog).toHaveTextContent("연 방법을 알 수 없는 터미널입니다. 이 터미널과 새 연결이 맞는지 확인해 주세요.");
  expect(within(dialog).queryByRole("button", { name: "프로젝트 연결 바꾸기" })).not.toBeInTheDocument();
  await userEvent.click(within(dialog).getByRole("radio", { name: "미연결" }));
  await userEvent.click(within(dialog).getByRole("button", { name: "확인하고 바꾸기" }));
  await waitFor(() => expect(wire.requests("terminal.set_project")).toHaveLength(1));
  expect(wire.request("terminal.set_project").params).toEqual({
    id: "s1",
    projectId: null,
    expect: { projectId: "a" },
    confirmed: true,
  });
});

test.each([
  { now: "b", shown: "family", next: "devbox", nextId: "a" },
  { now: null, shown: "미연결", next: "family", nextId: "b" },
])("after state_changed it shows $shown and sends that as expect", async ({ now, shown, next, nextId }) => {
  const { wire, dialog } = await openDialog(shell);
  await userEvent.click(within(dialog).getByRole("radio", { name: now === null ? "family" : "미연결" }));
  await userEvent.click(within(dialog).getByRole("button", { name: "프로젝트 연결 바꾸기" }));
  await waitFor(() => expect(wire.requests("terminal.set_project")).toHaveLength(1));
  fail(wire, { code: "terminal.state_changed", detail: { project_id: now } });
  expect(await within(dialog).findByRole("alert")).toHaveTextContent("그사이 터미널의 프로젝트 연결이 바뀌었습니다.");
  expect(dialog).toHaveTextContent(`지금 연결${shown}`);
  // The choice was made against the old link, so it has to be made again.
  expect(within(dialog).getByRole("button", { name: "프로젝트 연결 바꾸기" })).toBeDisabled();
  expect(wire.requests("terminal.set_project")).toHaveLength(1);
  await userEvent.click(within(dialog).getByRole("radio", { name: next }));
  await userEvent.click(within(dialog).getByRole("button", { name: "프로젝트 연결 바꾸기" }));
  await waitFor(() => expect(wire.requests("terminal.set_project")).toHaveLength(2));
  expect(wire.request("terminal.set_project", 1).params).toMatchObject({
    projectId: nextId,
    expect: { projectId: now },
  });
});

test("another refusal stays in the dialog", async () => {
  const { wire, dialog } = await openDialog(shell);
  await userEvent.click(within(dialog).getByRole("radio", { name: "family" }));
  await userEvent.click(within(dialog).getByRole("button", { name: "프로젝트 연결 바꾸기" }));
  await waitFor(() => expect(wire.requests("terminal.set_project")).toHaveLength(1));
  fail(wire, { code: "terminal.project_not_found", detail: { id: "b" } });
  expect(await within(dialog).findByRole("alert")).toHaveTextContent("터미널의 프로젝트를 찾을 수 없습니다.");
  expect(dialog).toHaveTextContent("지금 연결devbox");
});

async function openWithoutProjects() {
  const wire = await openMenu(shell, "waiting");
  await userEvent.click(screen.getByRole("menuitem", { name: "프로젝트 연결 바꾸기…" }));
  return { wire, dialog: await screen.findByRole("dialog", { name: "프로젝트 연결 바꾸기" }) };
}

test("says that the project list is still loading", async () => {
  const { dialog } = await openWithoutProjects();
  expect(within(dialog).getByRole("status")).toHaveTextContent("프로젝트 목록을 불러오고 있습니다");
  expect(within(dialog).queryByRole("alert")).not.toBeInTheDocument();
  expect(dialog).not.toHaveTextContent("프로젝트 확인 불가");
});

test("a failed project list can be loaded again", async () => {
  const { wire, dialog } = await openWithoutProjects();
  wire.fail("projects.list");
  const alert = await within(dialog).findByRole("alert");
  expect(alert).toHaveTextContent("프로젝트 목록을 불러오지 못했습니다.");
  expect(dialog).toHaveTextContent("지금 연결프로젝트 확인 불가");
  await userEvent.click(within(alert).getByRole("button", { name: "다시 시도" }));
  await waitFor(() => expect(wire.requests("projects.list")).toHaveLength(2));
  wire.reply("projects.list", { rev: "1", items: projects });
  expect(await within(dialog).findByRole("radio", { name: "family" })).toBeInTheDocument();
  expect(dialog).toHaveTextContent("지금 연결devbox");
  expect(within(dialog).queryByRole("alert")).not.toBeInTheDocument();
});

test("nothing closes the dialog while a change is pending", async () => {
  const { wire, dialog } = await openDialog(shell);
  await userEvent.click(within(dialog).getByRole("radio", { name: "family" }));
  await userEvent.click(within(dialog).getByRole("button", { name: "프로젝트 연결 바꾸기" }));
  await waitFor(() => expect(wire.requests("terminal.set_project")).toHaveLength(1));
  const cancel = within(dialog).getByRole("button", { name: "취소" });
  await waitFor(() => expect(cancel).toBeDisabled());
  await userEvent.keyboard("{Escape}");
  await userEvent.click(cancel);
  expect(screen.getByRole("dialog", { name: "프로젝트 연결 바꾸기" })).toBeInTheDocument();
  wire.reply("terminal.set_project", { rev: "2" });
  await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
});

test("the dialog stays when its shell leaves the list", async () => {
  const wire = new ProjectWire();
  const list = (sessions: Session[]) => (
    <TooltipProvider>
      <RpcProvider client={wire.client}>
        <SessionList
          sessions={sessions}
          loading={false}
          failed={false}
          disabled={false}
          scope={{ kind: "project", id: "a" }}
          onRetry={vi.fn()}
          onOpen={vi.fn()}
          onNew={vi.fn()}
          onEnded={vi.fn()}
        />
      </RpcProvider>
    </TooltipProvider>
  );
  const view = render(list([shell]));
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  await userEvent.click(screen.getByRole("button", { name: "빌드 메뉴" }));
  await userEvent.click(await screen.findByRole("menuitem", { name: "프로젝트 연결 바꾸기…" }));
  await screen.findByRole("dialog");
  // Another window moved the shell out of this project, and the list was read again.
  view.rerender(list([]));
  expect(screen.getByRole("dialog", { name: "프로젝트 연결 바꾸기" })).toBeInTheDocument();
});
