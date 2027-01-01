import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { Run } from "../../rpc/gen/rpc";
import { RpcProvider } from "../../rpc/RpcProvider";
import { ProjectWire } from "../projects/test-wire";
import { CheckEvidence, checkLabel } from "./CheckEvidence";
import { runFixture } from "./test-wire";

const run: Run = {
  ...runFixture,
  kind: "task",
  state: "exited",
  defId: "test",
  exit: { attemptId: "attempt-1", code: 0, endedMs: 2, by: "wrapper" },
};
const recheck = { runId: run.id, expect: "seen", snapshot: "reviewed" };
const lineage = {
  runId: run.id,
  startedMs: 1,
  origin: "direct",
  blockedBy: null,
  previous: null,
  dependencies: [{ runId: "db", definition: "postgres", attemptId: "old", reused: true, changedDefinition: true }],
  blocked: [{ requested: "web", origin: "launch", blockedBy: run.id, attemptId: "attempt-1", atMs: 3 }],
};
const snapshot = { head: "abc123", index: "i", changes: "p", worktree: "w", definition: "d" };
const proof = {
  run,
  before: snapshot,
  after: snapshot,
  current: snapshot,
  validity: "current",
  recheck,
  previous: "earlier",
  rechecks: ["again"],
  unresolved: [{ runId: "other", definition: "lint" }],
  historyLimited: true,
} as const;

test("a passing exit belongs to one attempt and a verified snapshot", () => {
  expect(checkLabel(run, "current")).toBe("현재 코드에서 통과");
  expect(checkLabel({ ...run, attemptId: "other" }, "current")).toBe("확인 불가");
  expect(checkLabel({ ...run, exit: null }, "current")).toBe("확인 불가");
  expect(checkLabel({ ...run, state: "failed" }, "current")).toBe("실패");
  expect(checkLabel(run, "changedDuring")).toBe("검사 중 변경");
  expect(checkLabel(run, "changedAfter")).toBe("검사 후 변경");
  expect(checkLabel(run, "unknown")).toBe("확인 불가");
  expect(checkLabel(undefined, "unknown")).toBe("검사하지 않음");
});

async function setup() {
  const wire = new ProjectWire();
  const view = render(
    <RpcProvider client={wire.client}>
      <CheckEvidence run={run} cwd="/repo" />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  expect(wire.requests("runtime.evidence")).toHaveLength(0);
  fireEvent.click(screen.getByRole("button", { name: "검사 근거와 실행 경로" }));
  await waitFor(() => expect(wire.requests("runtime.lineage").length).toBeGreaterThan(0));
  await act(async () => {
    wire.reply("runtime.lineage", lineage);
    wire.reply("runtime.evidence", proof);
  });
  await screen.findByText("현재 코드에서 통과");
  return { wire, view };
}

test("shows the real service and unresolved neighbors and submits only the confirmed run token", async () => {
  const { wire } = await setup();
  expect(screen.getByText(/기존 서비스 재사용 · 정의 변경/)).toBeVisible();
  expect(screen.getByText(/web 시작 안 됨/)).toBeVisible();
  expect(screen.getByRole("button", { name: /미해결.*lint/ })).toBeVisible();
  expect(screen.getByRole("button", { name: /이전 검사.*earlier/ })).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "이 실행 재검사" }));
  expect(wire.requests("runtime.recheck")).toHaveLength(0);
  fireEvent.click(screen.getByRole("button", { name: "재검사 실행" }));
  await waitFor(() => expect(wire.requests("runtime.recheck")).toHaveLength(1));
  expect(wire.request("runtime.recheck").params).toEqual(recheck);
});

test("a refreshed definition withdraws the previous confirmation", async () => {
  const { wire } = await setup();
  fireEvent.click(screen.getByRole("button", { name: "근거 새로고침" }));
  await waitFor(() => expect(wire.requests("runtime.evidence")).toHaveLength(2));
  await act(async () => {
    wire.reply("runtime.evidence", { ...proof, validity: "changedAfter", recheck: null });
    wire.reply("runtime.lineage", lineage);
  });
  await screen.findByText("검사 후 변경");
  expect(screen.queryByRole("button", { name: "이 실행 재검사" })).toBeNull();
  expect(wire.requests("runtime.recheck")).toHaveLength(0);
});

test("collapsing during submission keeps the same uncertain receipt and only looks it up", async () => {
  const { wire } = await setup();
  const click = (name: string) => fireEvent.click(screen.getByRole("button", { name }));
  click("이 실행 재검사");
  click("재검사 실행");
  await waitFor(() => expect(wire.requests("runtime.recheck")).toHaveLength(1));
  const first = wire.request("runtime.recheck");
  click("검사 근거와 실행 경로");
  click("검사 근거와 실행 경로");
  await screen.findByText("재검사 접수 중");
  await act(async () => wire.deliver({ type: "response", id: first.id, error: { code: "result_unknown" } }));
  await screen.findByRole("button", { name: "이전 재검사 접수 확인" });
  click("검사 근거와 실행 경로");
  click("검사 근거와 실행 경로");
  expect(wire.requests("runtime.recheck")).toHaveLength(1);
  click("이전 재검사 접수 확인");
  await waitFor(() => expect(wire.requests("runtime.recheck")).toHaveLength(2));
  expect(wire.request("runtime.recheck", 1)).toMatchObject({ type: "lookup", clientRequestId: first.clientRequestId });
});

test("a fresh read of different code disables an already open retry confirmation", async () => {
  const { wire } = await setup();
  const refresh = screen.getByRole("button", { name: "근거 새로고침" });
  fireEvent.click(screen.getByRole("button", { name: "이 실행 재검사" }));
  const confirm = screen.getByRole("button", { name: "재검사 실행" });
  expect(confirm).toBeEnabled();
  fireEvent.click(refresh);
  await waitFor(() => expect(wire.requests("runtime.evidence")).toHaveLength(2));
  await act(async () => {
    wire.reply("runtime.evidence", { ...proof, current: { ...snapshot, changes: "edited" }, validity: "changedAfter" });
    wire.reply("runtime.lineage", lineage);
  });
  await waitFor(() => expect(confirm).toBeDisabled());
  expect(wire.requests("runtime.recheck")).toHaveLength(0);
});
