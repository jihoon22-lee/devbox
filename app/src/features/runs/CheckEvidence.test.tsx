import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { vi } from "vitest";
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

async function setup(wire = new ProjectWire(), second = false) {
  const onRetry = vi.fn();
  const panels = (selected: Run, readOnly = false) => (
    <RpcProvider client={wire.client}>
      <CheckEvidence run={selected} cwd="/repo" readOnly={readOnly} onRetry={onRetry} />
      {second && <CheckEvidence run={run} cwd="/repo" />}
    </RpcProvider>
  );
  const view = render(panels(run));
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  expect(wire.requests("runtime.evidence")).toHaveLength(0);
  fireEvent.click(screen.getAllByRole("button", { name: "검사 근거와 실행 경로" })[0]!);
  await waitFor(() => expect(wire.requests("runtime.lineage").length).toBeGreaterThan(0));
  await act(async () => {
    wire.reply("runtime.lineage", lineage);
    wire.reply("runtime.evidence", proof);
  });
  await screen.findByText("현재 코드에서 통과");
  return { wire, view, onRetry, show: (selected: Run, readOnly = false) => view.rerender(panels(selected, readOnly)) };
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

test("an expired recheck receipt can be set aside only after reviewing fresh history, without resending", async () => {
  const { wire } = await setup();
  const click = (name: string) => fireEvent.click(screen.getByRole("button", { name }));
  click("이 실행 재검사");
  click("재검사 실행");
  await waitFor(() => expect(wire.requests("runtime.recheck")).toHaveLength(1));
  const first = wire.request("runtime.recheck");
  await act(async () => wire.deliver({ type: "response", id: first.id, error: { code: "result_unknown" } }));
  await screen.findByRole("button", { name: "이전 재검사 접수 확인" });
  const later = Date.now() + 600_001;
  const clock = vi.spyOn(Date, "now").mockReturnValue(later);
  try {
    click("이전 재검사 접수 확인");
    await waitFor(() => expect(screen.queryByText("재검사 접수 중")).toBeNull());
    expect(wire.requests("runtime.recheck")).toHaveLength(1);
    const premature = screen.queryByRole("button", { name: "새 요청으로 전환" });
    if (premature) expect(premature).toBeDisabled();
    await act(async () => {
      wire.reply("runtime.lineage", lineage);
      wire.reply("runtime.evidence", proof);
    });
    await waitFor(() => expect(screen.getByRole("button", { name: "근거 새로고침" })).toBeEnabled());
    click("근거 새로고침");
    await act(async () => {
      wire.reply("runtime.lineage", lineage);
      wire.reply("runtime.evidence", proof);
    });
    const change = await screen.findByRole("button", { name: "새 요청으로 전환" });
    await waitFor(() => expect(change).toBeEnabled());
    fireEvent.click(change);
    expect(wire.requests("runtime.recheck")).toHaveLength(1);
    expect(screen.queryByRole("button", { name: "이전 재검사 접수 확인" })).toBeNull();
    click("이 실행 재검사");
    expect(wire.requests("runtime.recheck")).toHaveLength(1);
    click("재검사 실행");
    await waitFor(() => expect(wire.requests("runtime.recheck")).toHaveLength(2));
    const second = wire.request("runtime.recheck", 1);
    expect(second.clientRequestId).toBeTruthy();
    expect(second.clientRequestId).not.toBe(first.clientRequestId);
    expect(second.type).not.toBe("lookup");
  } finally {
    clock.mockRestore();
  }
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

const switchLabel = "새 요청으로 전환";
const lookupLabel = "이전 재검사 접수 확인";
const refreshLabel = "근거 새로고침";
const button = (name: string) => screen.getByRole("button", { name });
const click = (name: string) => fireEvent.click(button(name));

async function readBoth(wire: ProjectWire, action: () => void, evidence: unknown = proof, path: unknown = lineage) {
  const previous = ["runtime.evidence", "runtime.lineage"].map(
    (method) => [method, wire.requests(method).length] as const,
  );
  action();
  await waitFor(() => {
    for (const [method, count] of previous) expect(wire.requests(method).length).toBeGreaterThan(count);
  });
  await act(async () => {
    wire.reply("runtime.evidence", evidence);
    if (path) wire.reply("runtime.lineage", path);
    else wire.fail("runtime.lineage");
  });
  await waitFor(() => {
    for (const b of screen.getAllByRole("button", { name: refreshLabel })) expect(b).toBeEnabled();
  });
}

async function uncertain(wire: ProjectWire) {
  click("이 실행 재검사");
  click("재검사 실행");
  await waitFor(() => expect(wire.requests("runtime.recheck")).toHaveLength(1));
  const first = wire.request("runtime.recheck");
  await readBoth(wire, () =>
    act(() => wire.deliver({ type: "response", id: first.id, error: { code: "result_unknown" } })),
  );
  await screen.findByRole("button", { name: lookupLabel });
  return first;
}

class RestartWire extends ProjectWire {
  daemon = "first";
  override deliver(message: unknown) {
    if (message && typeof message === "object" && "type" in message && message.type === "welcome")
      return super.deliver({ ...message, daemonId: this.daemon });
    super.deliver(message);
  }
}

test("after a daemon change only two explicit matching reads can release the receipt", async () => {
  const wire = new RestartWire();
  await setup(wire);
  await uncertain(wire);
  await readBoth(wire, () => click(refreshLabel));
  expect(screen.queryByRole("button", { name: switchLabel })).toBeNull();
  act(() => wire.close());
  wire.daemon = "second";
  await readBoth(wire, () => act(() => wire.connect()));
  expect(button(switchLabel)).toBeDisabled();
  expect(screen.getByText(/두 번 실행될 수 있습니다/)).toBeVisible();
  await readBoth(wire, () => click(refreshLabel), proof, null);
  expect(button(switchLabel)).toBeDisabled();
  await readBoth(wire, () => click(refreshLabel), proof, { ...lineage, startedMs: 3 });
  expect(button(switchLabel)).toBeDisabled();
  await readBoth(wire, () => click(refreshLabel), { ...proof, run: { ...run, attemptId: "different" } });
  expect(button(switchLabel)).toBeDisabled();
  await readBoth(wire, () => click(refreshLabel));
  await waitFor(() => expect(button(switchLabel)).toBeEnabled());
  expect(button("후속 재검사 · again")).toBeVisible();
  const sub = wire.sent.filter((m) => m.type === "subscribe" && m.topic === "runtime.changed").at(-1)!;
  act(() => wire.deliver({ type: "event", subId: sub.id, rev: "2", payload: { rev: "2", projectId: "p" } }));
  expect(button(switchLabel)).toBeDisabled();
  expect(wire.requests("runtime.recheck")).toHaveLength(1);
});

test("a review started while a lookup is in flight cannot set it aside after expiry", async () => {
  const { wire } = await setup();
  await uncertain(wire);
  click(lookupLabel);
  await waitFor(() => expect(wire.requests("runtime.recheck")).toHaveLength(2));
  const lookup = wire.request("runtime.recheck", 1);
  expect(lookup.type).toBe("lookup");
  const clock = vi.spyOn(Date, "now").mockReturnValue(Date.now() + 600_001);
  try {
    await readBoth(wire, () => click(refreshLabel));
    await act(async () => wire.deliver({ type: "response", id: lookup.id, error: { code: "request_capacity" } }));
    await waitFor(() => expect(screen.queryByText("재검사 접수 중")).toBeNull());
    expect(button(switchLabel)).toBeDisabled();
    await readBoth(wire, () => click(refreshLabel));
    await waitFor(() => expect(button(switchLabel)).toBeEnabled());
    expect(wire.requests("runtime.recheck")).toHaveLength(2);
  } finally {
    clock.mockRestore();
  }
});

test("a clock correction that restores lookup keeps the very first request ID", async () => {
  const { wire } = await setup();
  const earlier = Date.now() - 60_000;
  const first = await uncertain(wire);
  const clock = vi.spyOn(Date, "now").mockReturnValue(earlier);
  try {
    await readBoth(wire, () => click(refreshLabel));
    await waitFor(() => expect(button(switchLabel)).toBeEnabled());
  } finally {
    clock.mockRestore();
  }
  click(switchLabel);
  await screen.findByRole("button", { name: lookupLabel });
  click(lookupLabel);
  await waitFor(() => expect(wire.requests("runtime.recheck")).toHaveLength(2));
  expect(wire.request("runtime.recheck", 1)).toMatchObject({ type: "lookup", clientRequestId: first.clientRequestId });
});

test("a second panel cannot use a first panel's review or leave a stale decision enabled", async () => {
  const { wire } = await setup(new ProjectWire(), true);
  await uncertain(wire);
  const clock = vi.spyOn(Date, "now").mockReturnValue(Date.now() + 600_001);
  const buttons = (name: string) => screen.getAllByRole("button", { name });
  try {
    await readBoth(wire, () => fireEvent.click(buttons("검사 근거와 실행 경로")[1]!));
    await readBoth(wire, () => fireEvent.click(buttons(refreshLabel)[0]!));
    await waitFor(() => expect(buttons(switchLabel)[0]).toBeEnabled());
    expect(buttons(switchLabel)[1]).toBeDisabled();
    await readBoth(wire, () => fireEvent.click(buttons(refreshLabel)[1]!));
    await waitFor(() => expect(buttons(switchLabel)[1]).toBeEnabled());
    expect(buttons(switchLabel)[0]).toBeDisabled();
    fireEvent.click(buttons(switchLabel)[1]!);
    expect(screen.queryAllByRole("button", { name: switchLabel })).toHaveLength(0);
    expect(wire.requests("runtime.recheck")).toHaveLength(1);
  } finally {
    clock.mockRestore();
  }
});

test("read-only views and a different attempt cannot consume an earlier receipt", async () => {
  const { wire, show } = await setup();
  const first = await uncertain(wire);
  await readBoth(wire, () => show(run, true));
  for (const name of [lookupLabel, switchLabel, "이 실행 재검사"])
    expect(screen.queryByRole("button", { name })).toBeNull();
  const later = { ...run, attemptId: "a2", exit: { ...run.exit!, attemptId: "a2" } };
  await readBoth(wire, () => show(later), { ...proof, run: later, recheck: { ...recheck, expect: "a2" } });
  expect(await screen.findByText(/다른 시도에 접수 여부/)).toBeVisible();
  expect(screen.queryByRole("button", { name: lookupLabel })).toBeNull();
  expect(button("이 실행 재검사")).toBeEnabled();
  expect(wire.requests("runtime.recheck")).toHaveLength(1);
  await readBoth(wire, () => show(run));
  click(lookupLabel);
  await waitFor(() => expect(wire.requests("runtime.recheck")).toHaveLength(2));
  expect(wire.request("runtime.recheck", 1)).toMatchObject({ type: "lookup", clientRequestId: first.clientRequestId });
});

test("a reply for a previous attempt cannot open over the current selection", async () => {
  const { wire, show, onRetry } = await setup();
  click("이 실행 재검사");
  click("재검사 실행");
  await waitFor(() => expect(wire.requests("runtime.recheck")).toHaveLength(1));
  const later = { ...run, attemptId: "a2", exit: { ...run.exit!, attemptId: "a2" } };
  await readBoth(wire, () => show(later), { ...proof, run: later });
  expect(button("이 실행 재검사")).toBeDisabled();
  await act(async () => wire.reply("runtime.recheck", { ...run, id: "earlier-result" }));
  await waitFor(() => expect(screen.queryByText("재검사 접수 중")).toBeNull());
  expect(onRetry).not.toHaveBeenCalled();
  expect(wire.requests("runtime.recheck")).toHaveLength(1);
});
