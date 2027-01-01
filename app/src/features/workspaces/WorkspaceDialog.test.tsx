import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { RpcProvider } from "../../rpc/RpcProvider";
import { snapshot, WorkspaceWire, workspaceId } from "./fixtures";
import { WorkspaceDialog } from "./WorkspaceDialog";

const button = (name: string) => screen.getByRole("button", { name });
const check = (name: string) => screen.getByRole("checkbox", { name });
const prepare = "작업 폴더 만들고 도구 시작";
function display(wire = new WorkspaceWire()) {
  render(
    <RpcProvider client={wire.client}>
      <WorkspaceDialog close={vi.fn()} />
    </RpcProvider>,
  );
  return wire;
}
async function selected(wire = new WorkspaceWire()) {
  display(wire);
  fireEvent.click(await screen.findByRole("button", { name: "연동 열기" }));
  await waitFor(() => expect(check("devbox 준비")).toBeEnabled());
  return wire;
}
async function preview() {
  fireEvent.click(check("family 준비"));
  fireEvent.click(button("선택한 프로젝트 준비"));
  await waitFor(() => expect(button(prepare)).toBeEnabled());
}

test("the second repository can be retried separately without recreating the first task", async () => {
  const wire = await selected();
  fireEvent.click(check("devbox 준비"));
  await preview();
  expect(screen.getAllByText(/echo \*\*\*/)).toHaveLength(2);
  expect(screen.getByText(/터미널은 도구의 기본 설정/)).toBeVisible();
  expect(screen.queryByText(/HIDDEN/)).toBeNull();
  expect(wire.requests("workspaces.prepare")).toHaveLength(0);
  fireEvent.click(button(prepare));
  await waitFor(() => expect(wire.requests("workspaces.prepare")).toHaveLength(1));
  expect(wire.request("workspaces.prepare").params).toEqual({
    id: workspaceId,
    expect: "preview-1",
    projects: ["a", "b"],
  });
  wire.status = snapshot(4, true, "failed");
  await act(async () => wire.reply("workspaces.prepare", wire.status));
  expect(await screen.findByRole("button", { name: "devbox 작업 열기" })).toBeVisible();
  expect(screen.queryByRole("checkbox", { name: "devbox 준비" })).toBeNull();
  expect(screen.getByText(/준비하지 못했습니다/)).toBeVisible();
  await preview();
  fireEvent.click(button(prepare));
  await waitFor(() => expect(wire.requests("workspaces.prepare")).toHaveLength(2));
  expect(wire.request("workspaces.prepare", 1).params).toEqual({
    id: workspaceId,
    expect: "preview-4",
    projects: ["b"],
  });
  expect(wire.requests("agents.discard")).toHaveLength(0);
});

test("an unconfirmed receipt cannot start another task", async () => {
  const wire = new WorkspaceWire();
  wire.status = snapshot(3, false, "unconfirmed");
  await selected(wire);
  expect(check("family 준비")).toBeDisabled();
  expect(screen.getByText(/작업 생성 여부를 확인하지 못했습니다/)).toBeVisible();
  expect(wire.requests("workspaces.prepare")).toHaveLength(0);
});

test("a changed version or disconnect invalidates an approval without retrying", async () => {
  const wire = await selected();
  await preview();
  await act(async () => wire.change(snapshot(2)));
  await waitFor(() => expect(screen.queryByRole("button", { name: prepare })).toBeNull());
  await waitFor(() => expect(check("family 준비")).toBeEnabled());
  await preview();
  await act(async () => wire.close());
  expect(screen.queryByRole("button", { name: prepare })).toBeNull();
  await act(async () => wire.connect());
  await waitFor(() => expect(check("devbox 준비")).toBeEnabled());
  expect(wire.requests("workspaces.prepare")).toHaveLength(0);
});

test("the initial ACK and agent changes while a read is pending queue one fresh status without cancelling", async () => {
  const wire = new WorkspaceWire();
  wire.holdStatus = true;
  display(wire);
  fireEvent.click(await screen.findByRole("button", { name: "연동 열기" }));
  await waitFor(() => expect(wire.requests("workspaces.status")).toHaveLength(1));
  const event = wire.sent.findLast((msg) => msg.topic === "agents.changed")!;
  const announce = (rev: string) => wire.deliver({ type: "event", subId: event.id, rev, payload: { id: "t1", rev } });
  await act(async () => wire.reply("workspaces.status", wire.status));
  await waitFor(() => expect(wire.requests("workspaces.status")).toHaveLength(2));
  await act(async () => {
    announce("2");
    announce("3");
    announce("4");
  });
  expect(wire.requests("workspaces.status")).toHaveLength(2);
  await act(async () => wire.reply("workspaces.status", wire.status));
  await waitFor(() => expect(wire.requests("workspaces.status")).toHaveLength(3), { timeout: 3000 });
  expect(
    wire.sent.some((m) => m.type === "cancel" && wire.requests("workspaces.status").some((req) => req.id === m.id)),
  ).toBe(false);
  await act(async () => wire.reply("workspaces.status", { ...snapshot(1, true), expect: "task-changed" }));
  expect(await screen.findByRole("button", { name: "devbox 작업 열기" })).toBeVisible();
});

test("a stale trust preview is rejected without granting permission", async () => {
  const wire = await selected();
  wire.trusted = false;
  fireEvent.click(check("family 준비"));
  fireEvent.click(button("선택한 프로젝트 준비"));
  expect(await screen.findByText(/실행 승인을 확인하지 못했습니다/)).toBeVisible();
  expect(button(prepare)).toBeDisabled();
  expect(wire.requests("projects.trust_approve")).toHaveLength(0);
  expect(wire.requests("workspaces.prepare")).toHaveLength(0);
});

test("a different copy path with identical counts and an unchanged workspace token cannot be approved", async () => {
  const wire = await selected();
  wire.configDigest = "other-digest";
  wire.copy = "unrelated/config";
  fireEvent.click(check("family 준비"));
  fireEvent.click(button("선택한 프로젝트 준비"));
  expect(await screen.findByText(/명령이나 복사 설정이 바뀌었습니다/)).toBeVisible();
  expect(button(prepare)).toBeDisabled();
  expect(wire.requests("workspaces.prepare")).toHaveLength(0);
  expect(wire.requests("secrets.mask")).toHaveLength(0);
});

test("editing links an explicitly chosen owned task and saves only editable fields", async () => {
  const wire = await selected();
  fireEvent.click(button("공간 편집"));
  const task = await screen.findByRole("combobox", { name: "devbox 기존 작업" });
  await screen.findByRole("option", { name: /작업 t1/ });
  expect(screen.queryByRole("option", { name: /directory|other-base/ })).toBeNull();
  fireEvent.change(task, { target: { value: "t1" } });
  fireEvent.click(button("계획 추가"));
  fireEvent.change(screen.getByRole("textbox", { name: "계획 1" }), { target: { value: "검사 결과 검토" } });
  fireEvent.click(check("계획 1 완료"));
  fireEvent.click(button("저장 내용 확인"));
  expect(wire.requests("workspaces.save")).toHaveLength(0);
  expect(within(screen.getByRole("dialog", { name: "공간 저장 확인" })).queryByText(/멤버 제거/)).toBeNull();
  fireEvent.click(button("확인하고 저장"));
  await waitFor(() => expect(wire.requests("workspaces.save")).toHaveLength(1));
  const common = { baseBranch: "main", profile: "claude", mode: "cli" };
  expect(wire.request("workspaces.save").params).toEqual({
    id: workspaceId,
    name: "연동",
    expect: 1,
    plan: [{ text: "검사 결과 검토", done: true }],
    members: [
      { ...common, projectId: "a", role: "서버", task: "t1" },
      { ...common, projectId: "b", role: "화면", task: null },
    ],
  });
  expect(wire.requests("workspaces.prepare")).toHaveLength(0);
});

test("an editor retains a draft but cannot overwrite a change in another window", async () => {
  const wire = await selected();
  fireEvent.click(button("공간 편집"));
  const name = await screen.findByRole("textbox", { name: "공간 이름" });
  fireEvent.change(name, { target: { value: "내 편집" } });
  await act(async () => wire.change(snapshot(3, true)));
  expect(await screen.findByText(/다른 창에서 공간을 변경/)).toBeVisible();
  expect(name).toHaveValue("내 편집");
  expect(button("저장 내용 확인")).toBeDisabled();
  expect(wire.requests("workspaces.save")).toHaveLength(0);
});

test("direct deletion requires the version and leaves every task, branch and directory alone", async () => {
  const wire = await selected();
  fireEvent.click(button("공간 삭제"));
  expect(await screen.findByText(/작업과 브랜치, 작업 폴더는 그대로/)).toBeVisible();
  expect(wire.requests("workspaces.remove")).toHaveLength(0);
  fireEvent.click(button("공간만 삭제"));
  await waitFor(() => expect(wire.requests("workspaces.remove")).toHaveLength(1));
  expect(wire.request("workspaces.remove").params).toEqual({ id: workspaceId, expect: 1 });
  expect(wire.requests("agents.close")).toHaveLength(0);
  expect(wire.requests("agents.discard")).toHaveLength(0);
});

test("an untrusted chat requires a separate folder settings decision in the single-task dialog", async () => {
  const wire = new WorkspaceWire();
  wire.status = snapshot(2, false, "untrusted");
  wire.status.workspace.members[1]!.mode = "chat";
  await selected(wire);
  expect(check("family 준비")).toBeDisabled();
  expect(screen.getByText(/새 에이전트 작업에서.*도구 설정/)).toBeVisible();
  expect(wire.requests("projects.trust_approve")).toHaveLength(0);
});

test("disconnect preserves editor input but revokes a previous save confirmation", async () => {
  const wire = await selected();
  fireEvent.click(button("공간 편집"));
  await waitFor(() => expect(button("저장 내용 확인")).toBeEnabled());
  fireEvent.click(button("저장 내용 확인"));
  await act(async () => wire.close());
  await act(async () => wire.connect());
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  expect(button("확인하고 저장")).toBeDisabled();
  fireEvent.click(button("돌아가기"));
  expect(screen.getByRole("textbox", { name: "공간 이름" })).toHaveValue("연동");
  expect(wire.requests("workspaces.save")).toHaveLength(0);
});

test("a recovered receipt exposes the confirmed task and a linked task can be detached without closing it", async () => {
  const wire = new WorkspaceWire();
  wire.status = snapshot(2, true, "unconfirmed");
  const second = wire.status.members[1]!;
  second.task = "recovered";
  second.state = "idle";
  second.issue = null;
  display(wire);
  fireEvent.click(await screen.findByRole("button", { name: "연동 열기" }));
  expect(await screen.findByRole("button", { name: "family 작업 열기" })).toBeVisible();
  fireEvent.click(button("공간 편집"));
  fireEvent.click(await screen.findByRole("button", { name: "devbox 연결 해제" }));
  await waitFor(() => expect(button("저장 내용 확인")).toBeEnabled());
  fireEvent.click(button("저장 내용 확인"));
  expect(screen.getByText(/작업 t1 연결 해제/)).toBeVisible();
  fireEvent.click(button("확인하고 저장"));
  await waitFor(() => expect(wire.requests("workspaces.save")).toHaveLength(1));
  expect(wire.request("workspaces.save").params).toMatchObject({
    members: [
      { projectId: "a", task: null },
      { projectId: "b", task: null },
    ],
  });
  expect(wire.requests("agents.close")).toHaveLength(0);
});

test.each(["closed", "failed"])(
  "a recovered %s task can be linked, then explicitly detached while retaining other edits",
  async (state) => {
    const wire = new WorkspaceWire();
    wire.status = snapshot(2, false, "unconfirmed");
    const member = wire.status.members[1]!;
    member.task = "recovered";
    member.state = state;
    member.issue = state === "failed" ? "failed" : null;
    await selected(wire);
    fireEvent.click(button("공간 편집"));
    fireEvent.change(await screen.findByRole("textbox", { name: "devbox 역할" }), { target: { value: "사용자 수정" } });
    fireEvent.click(button("family 복원된 작업 연결 확정"));
    await waitFor(() => expect(button("저장 내용 확인")).toBeEnabled());
    fireEvent.click(button("저장 내용 확인"));
    fireEvent.click(button("확인하고 저장"));
    await waitFor(() => expect(wire.requests("workspaces.save")).toHaveLength(1));
    expect(wire.request("workspaces.save").params).toMatchObject({
      expect: 2,
      members: [
        { projectId: "a", role: "사용자 수정", task: null },
        { projectId: "b", task: "recovered" },
      ],
    });
    const next = snapshot(3);
    next.members[1] = member;
    next.workspace.members[0]!.role = "사용자 수정";
    next.workspace.members[1]!.task = "recovered";
    wire.status = next;
    await act(async () => wire.reply("workspaces.save", next.workspace));
    await waitFor(() => expect(button("공간 편집")).toBeEnabled());
    fireEvent.click(button("공간 편집"));
    fireEvent.click(await screen.findByRole("button", { name: "family 연결 해제" }));
    await waitFor(() => expect(button("저장 내용 확인")).toBeEnabled());
    fireEvent.click(button("저장 내용 확인"));
    expect(screen.getByText(/작업 recovered 연결 해제/)).toBeVisible();
    fireEvent.click(button("확인하고 저장"));
    await waitFor(() => expect(wire.requests("workspaces.save")).toHaveLength(2));
    expect(wire.request("workspaces.save", 1).params).toMatchObject({
      expect: 3,
      members: [
        { projectId: "a", role: "사용자 수정", task: null },
        { projectId: "b", task: null },
      ],
    });
    expect(wire.requests("workspaces.prepare")).toHaveLength(0);
  },
);

test("a preparing member cannot be detached or replaced, and a deleted workspace preserves the draft", async () => {
  const wire = new WorkspaceWire();
  wire.status = snapshot(2, true);
  wire.status.members[0]!.state = "preparing";
  wire.status.members[0]!.issue = "readying";
  display(wire);
  fireEvent.click(await screen.findByRole("button", { name: "연동 열기" }));
  fireEvent.click(await screen.findByRole("button", { name: "공간 편집" }));
  expect(await screen.findByRole("button", { name: "devbox 연결 해제" })).toBeDisabled();
  expect(screen.getByRole("button", { name: "devbox 멤버 제거" })).toBeEnabled();
  const name = screen.getByRole("textbox", { name: "공간 이름" });
  fireEvent.change(name, { target: { value: "보존할 초안" } });
  wire.removed = true;
  wire.holdStatus = true;
  await act(async () => wire.change(snapshot(3)));
  expect(await screen.findByText(/다른 창에서 공간을 변경/)).toBeVisible();
  expect(name).toHaveValue("보존할 초안");
  expect(button("저장 내용 확인")).toBeDisabled();
});
