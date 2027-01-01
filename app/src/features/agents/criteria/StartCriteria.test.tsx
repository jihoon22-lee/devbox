import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { ProjectWire } from "../../projects/test-wire";
import { draftOf } from "../detail/drafts";
import { open } from "../start/start-dialog-fixture";
import { detached } from "../start/startDraft";
import { task } from "../test-fixtures";
import { forNewTask } from "./model";
import { useStartCriteria } from "./useStartCriteria";

test("a restored checklist carries no prior confirmation or client-supplied verdict", () => {
  expect(
    forNewTask([
      { label: "열기", source: { kind: "manual", checked: true } },
      { label: "읽기", source: { kind: "review", reviewed: true } },
      { label: "검사", source: { kind: "check", definition: "lint", passed: true, command: "untrusted" } },
    ]),
  ).toEqual([
    { label: "열기", source: { kind: "manual", checked: false } },
    { label: "읽기", source: { kind: "review", reviewed: false } },
    { label: "검사", source: { kind: "check", definition: "lint" } },
  ]);
});

test("detaching a deleted source keeps written criteria and clears their confirmations", () => {
  const { criteria } = detached({
    title: "새 작업",
    prompt: "다시 확인",
    criteria: [
      { label: "문서", source: { kind: "review", reviewed: true } },
      { label: "실행", source: { kind: "manual", checked: true } },
    ],
  });
  expect(criteria).toEqual([
    { label: "문서", source: { kind: "review", reviewed: false } },
    { label: "실행", source: { kind: "manual", checked: false } },
  ]);
});

test("conditions bind to the returned task ID once, and a failed save does not restart it", async () => {
  const user = userEvent.setup();
  const { wire, created } = await open({ items: [] });
  await user.click(screen.getByText("자세히"));
  await user.click(screen.getByRole("button", { name: "조건 추가" }));
  expect(screen.getByRole("button", { name: "시작" })).toBeDisabled();
  await user.type(screen.getByLabelText("1번 조건"), "첫 화면 확인");
  await user.click(screen.getByRole("button", { name: "시작" }));
  await waitFor(() => expect(wire.starts()).toHaveLength(1));
  expect(wire.starts()[0]).not.toHaveProperty("criteria");
  await act(async () => wire.reply("agents.start", task("created", "preparing")));
  await waitFor(() => expect(wire.requests("agents.set_criteria")).toHaveLength(1));
  expect(wire.request("agents.set_criteria").params).toEqual({
    id: "created",
    version: 0,
    items: [{ label: "첫 화면 확인", source: { kind: "manual", checked: false } }],
  });
  await act(async () => wire.fail("agents.set_criteria"));
  await user.click(await screen.findByRole("button", { name: "조건만 다시 저장" }));
  await waitFor(() => expect(wire.requests("agents.set_criteria")).toHaveLength(2));
  await act(async () => wire.reply("agents.set_criteria", { rev: "3" }));
  await waitFor(() => expect(created).toHaveBeenCalledWith("created"));
  expect(wire.starts()).toHaveLength(1);
});

test.each([true, false])("a held conversation keeps criteria until an explicit choice (keep %s)", async (keep) => {
  const wire = new ProjectWire();
  const created = vi.fn();
  const cleared = vi.fn();
  const id = keep ? "other-keep" : "other-skip";
  const draft = {
    ...detached({ title: "new", prompt: "이어 쓰기" }),
    past: { task: "original" },
    criteria: [{ label: "수동 검토", source: { kind: "review", reviewed: false } as const }],
  };
  function Form() {
    const criteria = useStartCriteria(created, cleared);
    return (
      <>
        <button type="button" onClick={() => void criteria.held(id, draft)}>
          이어지는 작업
        </button>
        {criteria.problem}
      </>
    );
  }
  render(
    <RpcProvider client={wire.client}>
      <Form />
    </RpcProvider>,
  );
  await userEvent.click(screen.getByRole("button", { name: "이어지는 작업" }));
  expect(await screen.findByText("수동 검토")).toBeVisible();
  expect(created).not.toHaveBeenCalled();
  expect(cleared).not.toHaveBeenCalled();
  expect(draftOf(id).text).toBe("");
  await userEvent.click(screen.getByRole("button", { name: keep ? "초안 유지하고 작업 열기" : "조건 빼고 작업 열기" }));
  await waitFor(() => expect(created).toHaveBeenCalledWith(id));
  expect(cleared).toHaveBeenCalledTimes(keep ? 0 : 1);
  expect(draftOf(id).text).toBe(keep ? "" : draft.prompt);
  expect(wire.requests("agents.set_criteria")).toHaveLength(0);
});
