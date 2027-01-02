import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { ProjectWire } from "../../projects/test-wire";
import { type ListHandle, ListProvider, useAsList } from "../chat/listHandle";
import { OutlineButton, PlanButton } from "./WorkPlan";

const step = { text: "사용자와 얘기", status: "completed" };
const raw = { id: "a", source: "tool", version: 2, steps: [step], position: 21, generation: 3, atMs: 99 };
const history = { latest: 2, plan: raw };
const mine = { latest: 0, plan: { ...raw, source: "user", version: 0, position: null, generation: null, steps: [] } };
function Place({ jump }: { jump: ListHandle["jump"] }) {
  useAsList({ jump, sees: () => "none", toEnd: () => {} });
  return null;
}
async function setup() {
  const wire = new ProjectWire();
  const jump = vi.fn(async () => true);
  render(
    <RpcProvider client={wire.client}>
      <ListProvider>
        <Place jump={jump} />
        <input aria-label="지시" defaultValue="미전송" />
        <OutlineButton id="a" />
        <PlanButton id="a" closed={false} conversation />
      </ListProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  expect(wire.requests("agents.outline")).toHaveLength(0);
  expect(wire.requests("agents.plan")).toHaveLength(0);
  return { wire, jump };
}
const click = (name: string) => userEvent.click(screen.getByRole("button", { name }));
async function reply(wire: ProjectWire, method: string, payload: unknown) {
  await waitFor(() => expect(wire.requests(method).length).toBeGreaterThan(0));
  await act(async () => wire.reply(method, payload));
}
test("the outline only requests short labels and asks the existing list for full navigation", async () => {
  const { wire, jump } = await setup();
  await click("대화 목차");
  await reply(wire, "agents.outline", {
    rows: [{ kind: "answer", position: 58, atMs: 1, label: "최근 답변" }],
    before: 58,
  });
  await screen.findByText("최근 답변");
  await click("앞쪽 목차");
  await waitFor(() => expect(wire.request("agents.outline", -1).params).toEqual({ id: "a", before: 58 }));
  await reply(wire, "agents.outline", {
    rows: [{ kind: "plan", position: 3, atMs: 1, label: "초기 계획" }],
    before: null,
  });
  await userEvent.click(await screen.findByText("초기 계획"));
  await waitFor(() => expect(jump).toHaveBeenCalledWith(3, "box"));
  expect(wire.requests("agents.timeline")).toHaveLength(0);
  expect(screen.getByRole("textbox", { name: "지시" })).toHaveValue("미전송");
});
test("progress changes have their own history and no completion side effects", async () => {
  const { wire } = await setup();
  await click("진행 계획");
  await reply(wire, "agents.plan", history);
  await screen.findByText(step.text);
  await click("변경 내역");
  await waitFor(() => expect(wire.request("agents.plan", -1).params).toEqual({ id: "a", source: "tool", version: 1 }));
  await reply(wire, "agents.plan", {
    latest: 2,
    plan: { ...raw, version: 1, steps: [{ ...step, status: "pending" }] },
  });
  await screen.findByText(/대기 → 완료/);
  expect(wire.requests("agents.set_plan")).toHaveLength(0);
  expect(wire.requests("agents.set_criteria")).toHaveLength(0);
});
test("personal plans use optimistic versions and preserve edits on conflict", async () => {
  const { wire } = await setup();
  await click("진행 계획");
  await reply(wire, "agents.plan", history);
  await screen.findByText(step.text);
  await click("내 계획");
  await waitFor(() => expect(wire.request("agents.plan", -1).params).toMatchObject({ source: "user" }));
  await reply(wire, "agents.plan", mine);
  await userEvent.click(await screen.findByRole("button", { name: "계획 편집" }));
  await click("단계 추가");
  const field = screen.getByRole("textbox", { name: "1번 단계" });
  fireEvent.change(field, { target: { value: "의견 확인" } });
  await click("계획 저장");
  await waitFor(() => expect(wire.requests("agents.set_plan")).toHaveLength(1));
  const sent = wire.request("agents.set_plan");
  expect(sent.params).toEqual({ id: "a", version: 0, steps: [{ text: "의견 확인", status: "pending" }] });
  await act(async () => wire.deliver({ type: "response", id: sent.id, error: { code: "agents.list_changed" } }));
  expect(await screen.findByRole("alert")).toHaveTextContent("다른 창");
  expect(field).toHaveValue("의견 확인");
  expect(wire.requests("agents.submit")).toHaveLength(0);
});

test("an earlier version has no jump to a timeline row overwritten by the latest plan", async () => {
  const { wire } = await setup();
  await click("진행 계획");
  await reply(wire, "agents.plan", { ...history, plan: { ...raw, steps: [] } });
  await screen.findByText("도구가 계획의 모든 단계를 지웠습니다.");
  expect(screen.getByRole("button", { name: "대화에서 보기" })).toBeVisible();
  await click("이전 버전");
  await waitFor(() => expect(wire.request("agents.plan", -1).params).toMatchObject({ version: 1 }));
  await reply(wire, "agents.plan", { latest: 2, plan: { ...raw, version: 1 } });
  await screen.findByText(step.text);
  expect(screen.queryByRole("button", { name: "대화에서 보기" })).toBeNull();
});

test("latest outline and plan re-read after browsing back even within the normal cache lifetime", async () => {
  const { wire } = await setup();
  await click("대화 목차");
  const row = { kind: "user", position: 77, atMs: 2, label: "작은 후속 지시" };
  await reply(wire, "agents.outline", { rows: [row], before: 77 });
  await screen.findByText(row.label);
  await click("앞쪽 목차");
  await waitFor(() => expect(wire.request("agents.outline", -1).params).toMatchObject({ before: 77 }));
  await reply(wire, "agents.outline", { rows: [{ ...row, position: 3, label: "예전 지시" }], before: null });
  await screen.findByText("예전 지시");
  const count = wire.requests("agents.outline").length;
  await click("최신 목차");
  await waitFor(() => expect(wire.requests("agents.outline").length).toBeGreaterThan(count));
  await reply(wire, "agents.outline", { rows: [{ ...row, position: 78, label: "새 답변" }], before: 78 });
  await screen.findByText("새 답변");
  await click("닫기");
  await click("진행 계획");
  await reply(wire, "agents.plan", history);
  await screen.findByText(step.text);
  await click("이전 버전");
  await waitFor(() => expect(wire.request("agents.plan", -1).params).toMatchObject({ version: 1 }));
  await reply(wire, "agents.plan", { latest: 2, plan: { ...raw, version: 1, steps: [] } });
  await screen.findByText(/버전 1 ·/);
  const requests = wire.requests("agents.plan").length;
  await click("최신 버전");
  await waitFor(() => expect(wire.requests("agents.plan").length).toBeGreaterThan(requests));
  await reply(wire, "agents.plan", { latest: 3, plan: { ...raw, version: 3 } });
  await screen.findByText(/버전 3 ·/);
});
