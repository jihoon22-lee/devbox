import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { runFixture } from "../../runs/test-wire";
import { markDeleted, useDeleted } from "../history/deleted";
import { open } from "../start/start-dialog-fixture";
import { StartWire } from "../start/start-wire";
import { detached, forgetStart, readStart, useStartDraft } from "../start/startDraft";
import { runText } from "./model";
import { StartReferences } from "./StartReferences";

const reference = {
  kind: "log" as const,
  target: "test",
  start: 1,
  end: 1,
  revision: "unknown",
  excerpt: "로그 한 줄",
};
const context = { kind: "side" as const, origin: "gone", sources: [reference] };
const recipe = { profile: "codex", instruction: "다음 지시", criteria: [], workflowId: null };
const source = { id: "saved", name: "기존 목록", count: 1, version: 4, projectId: null, hasRecipe: true };
const pending = () => ({
  ...detached({ title: "", prompt: "저장한 지시" }),
  kind: "managed" as const,
  profile: "claude",
  context,
  sent: "cli" as const,
  mode: "cli" as const,
});
afterEach(() => {
  cleanup();
  useDeleted.setState(new Set<string>(), true);
});

test.each([
  [1, "실패"],
  [0, "당시 코드에서 통과"],
] as const)("a matching revision with exit code %d still requires a verified exit", (code, label) => {
  const run = {
    ...runFixture,
    state: "exited" as const,
    attemptId: "fresh",
    exit: { code, attemptId: "fresh", endedMs: 22, by: "wrapper" as const },
  };
  const proof = {
    run,
    validity: "current" as const,
    historyLimited: false,
    previous: null,
    rechecks: [],
    unresolved: [],
    recheck: null,
    current: null,
    before: null,
    after: null,
  };
  expect(runText(proof)).toContain(label);
  if (code) expect(runText(proof)).not.toContain("통과");
  expect(runText({ ...proof, run: { ...run, attemptId: "later" } })).not.toContain("통과");
});

test("a side task whose start may have reached the daemon keeps its request receipt after deletion", () => {
  const draft = pending();
  useStartDraft.getState().save(draft);
  forgetStart(new Set(["gone"]));
  expect(readStart()).toMatchObject({ sent: "cli", requestId: draft.requestId, context });
});

test.each([true, false])("deleting the origin cannot replay the old request after lookup (found %s)", async (found) => {
  const draft = pending();
  markDeleted(["gone"]);
  const { wire, created } = await open({
    items: [],
    filled: draft,
    answers: {
      "secrets.mask": ({ text }) => ({ result: { text, count: 0 } }),
      "agents.started": () => ({ result: found ? { id: "already", same: true } : null }),
    },
  });
  const yes = await screen.findByLabelText("이 도구와 위치에 위의 글 전체를 보냅니다");
  await waitFor(() => expect(yes).not.toHaveAttribute("aria-disabled", "true"));
  fireEvent.click(yes);
  const start = screen.getByRole("button", { name: "시작" });
  await waitFor(() => expect(start).toBeEnabled());
  fireEvent.click(start);
  await waitFor(() => expect(wire.requests("agents.started")).toHaveLength(1));
  if (found) await waitFor(() => expect(created).toHaveBeenCalledWith("already"));
  else expect(await screen.findByText(/앞의 작업을 찾을 수 없습니다/)).toBeVisible();
  expect(wire.starts()).toHaveLength(0);
  expect(wire.requests("agents.link_task")).toHaveLength(0);
});

test("replacing a prompt requires explicit consent that cannot change mid-check", async () => {
  const change = vi.fn();
  const wire = new StartWire({});
  wire.answers["agents.bundles"] = () => ({ result: { items: [source] } });
  wire.answers["agents.bundle"] = () => ({ result: { ...source, recipe, sources: [reference] } });
  const draft = detached({ prompt: "기존 지시", title: "직접 쓴 제목" });
  render(
    <RpcProvider client={wire.client}>
      <StartReferences draft={draft} change={change} disabled={false} />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  fireEvent.click(screen.getByRole("button", { name: "참고 자료 고르기" }));
  await screen.findByText(/기존 목록/);
  fireEvent.change(screen.getByLabelText("저장한 자료 묶음"), { target: { value: source.id } });
  fireEvent.click(await screen.findByLabelText(/지시문·도구·완료 조건도 사용/));
  const ok = screen.getByRole("button", { name: "선택한 자료 사용" });
  expect(ok).toBeDisabled();
  const yes = screen.getByLabelText(/기존 지시문, 도구/);
  fireEvent.click(yes);
  fireEvent.click(ok);
  await waitFor(() => expect(wire.requests("secrets.mask")).toHaveLength(1));
  expect(yes).toBeDisabled();
  expect(change).not.toHaveBeenCalled();
  await act(async () =>
    wire.reply("secrets.mask", { text: (wire.request("secrets.mask").params as { text: string }).text, count: 0 }),
  );
  await waitFor(() =>
    expect(change).toHaveBeenCalledWith(
      expect.objectContaining({ prompt: recipe.instruction, chosen: undefined, delegation: undefined }),
    ),
  );
});
