import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { RpcProvider } from "../../../rpc/RpcProvider";
import * as navigation from "../../../shell/openMain";
import { ProjectWire } from "../../projects/test-wire";
import { CriteriaButton } from "./Criteria";

const source = { kind: "manual", checked: false };
const manual = { label: "구성 확인", source, status: "pending", runId: null, resultMark: null, resultMs: null };
const check = {
  ...manual,
  label: "단위 검사",
  source: { kind: "check", definition: "[agent] test" },
  status: "changedAfter",
  runId: "run-1",
};
const result = {
  ...manual,
  label: "답변 수신",
  source: { kind: "result", task: "b" },
  resultMark: "news:10",
  resultMs: 12,
  status: "passed",
};
const view = { id: "a", version: 3, items: [manual, check, result], closedMs: null };

async function open(closed = false) {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <CriteriaButton id="a" closed={closed} />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  expect(wire.requests("agents.criteria")).toHaveLength(0);
  await userEvent.click(screen.getByRole("button", { name: "완료 조건" }));
  // A subscription ACK can replace the first read. Only the newest response is authoritative.
  await waitFor(() => expect(wire.requests("agents.criteria").length).toBeGreaterThan(0));
  await act(async () => wire.reply("agents.criteria", closed ? { ...view, closedMs: 53 } : view));
  await screen.findByText("구성 확인");
  return wire;
}

test("a versioned edit sends only the sources and leaves stale forms intact", async () => {
  const wire = await open();
  const dialog = within(screen.getByRole("dialog", { name: "완료 조건" }));
  expect(dialog.getByText("검사 · 검사 후 변경됨")).toBeVisible();
  expect(dialog.getByRole("button", { name: "실행 run-1 열기" })).toBeEnabled();
  expect(dialog.getByRole("button", { name: "작업 b 열기" })).toBeEnabled();
  expect(dialog.getByText(/news:10/)).toBeVisible();
  await userEvent.click(dialog.getByRole("button", { name: "조건 편집" }));
  await userEvent.click(dialog.getByRole("checkbox", { name: "1번 직접 확인" }));
  await userEvent.click(dialog.getByRole("button", { name: "조건 저장" }));
  await waitFor(() => expect(wire.requests("agents.set_criteria")).toHaveLength(1));
  expect(wire.request("agents.set_criteria").params).toEqual({
    id: "a",
    version: 3,
    items: [
      { label: manual.label, source: { ...source, checked: true } },
      { label: check.label, source: check.source },
      { label: result.label, source: result.source },
    ],
  });
  await act(async () =>
    wire.deliver({
      type: "response",
      id: wire.request("agents.set_criteria").id,
      error: { code: "agents.list_changed" },
    }),
  );
  expect(await dialog.findByRole("alert")).toHaveTextContent("다른 창");
  expect(dialog.getByRole("checkbox", { name: "1번 직접 확인" })).toBeChecked();
  expect(wire.requests("agents.start")).toHaveLength(0);
});

test("a closed task shows the historical conditions without an edit action", async () => {
  await open(true);
  expect(screen.getByText(/닫을 때/)).toBeVisible();
  expect(screen.queryByRole("button", { name: "조건 편집" })).toBeNull();
});

test("a disconnected open task no longer claims an earlier pass", async () => {
  const wire = await open();
  expect(screen.getByText("작업 결과 · 충족")).toBeVisible();
  await act(async () => wire.close());
  expect(await screen.findByText("연결 후 다시 확인")).toBeVisible();
  expect(screen.queryByText("작업 결과 · 충족")).toBeNull();
  expect(screen.queryByRole("button", { name: "조건 편집" })).toBeNull();
  expect(screen.getByRole("button", { name: "다시 확인" })).toBeDisabled();
});

test("a disconnected draft is kept but cannot be submitted", async () => {
  const wire = await open();
  await userEvent.click(screen.getByRole("button", { name: "조건 편집" }));
  await act(async () => wire.close());
  expect(await screen.findByText("연결 후 다시 확인")).toBeVisible();
  expect(screen.getByLabelText("1번 조건")).toBeDisabled();
  expect(screen.getByRole("button", { name: "조건 저장" })).toBeDisabled();
  expect(wire.requests("agents.set_criteria")).toHaveLength(0);
});

test("a popout asks the main window to open the recorded run", async () => {
  const previous = window.name;
  const send = vi.spyOn(navigation, "openMain").mockImplementation(() => {});
  try {
    window.name = "popout-agent";
    await open();
    await userEvent.click(screen.getByRole("button", { name: "실행 run-1 열기" }));
    expect(send).toHaveBeenCalledWith({ run: "run-1" });
  } finally {
    send.mockRestore();
    window.name = previous;
  }
});
