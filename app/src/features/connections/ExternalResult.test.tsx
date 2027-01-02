import { fireEvent, render, screen, within } from "@testing-library/react";
import type { ExternalSnapshot, ExternalTask } from "../../rpc/gen/rpc";
import { RpcProvider } from "../../rpc/RpcProvider";
import { CATALOG } from "../agents/structured/model";
import { ProjectWire } from "../projects/test-wire";
import { ExternalResult } from "./ExternalResult";

function task(changes: Partial<ExternalSnapshot> = {}): ExternalTask {
  return {
    header: {
      id: "local",
      connection: "connection",
      version: 2,
      origin: null,
      previous: null,
      operation: "send",
      delivery: "observed",
      state: "completed",
      remoteId: "remote",
      startedMs: 1,
      updatedMs: 2,
      update: 1,
      fault: null,
    },
    snapshot: {
      statusId: null,
      remoteId: "remote",
      contextId: "context",
      threadId: "thread",
      runId: "run",
      state: "completed",
      events: [
        { kind: "user", id: "receipt", name: null, text: "" },
        { kind: "tool", id: "same", name: "read", text: "arguments" },
        { kind: "toolResult", id: "same", name: "read", text: "tool output" },
        { kind: "answer", id: "answer", name: null, text: "answer text" },
      ],
      artifacts: [
        { name: "download", mime: "text/uri-list", text: "https://invalid.example/test" },
        { name: "report", mime: "text/plain", text: "report text" },
      ],
      interrupts: [],
      ...changes,
    },
  };
}

const check = (name: string) => screen.getByRole("checkbox", { name });
const button = (name: string) => screen.getByRole("button", { name });
const take = "선택한 내용 가져오기";

test("shows snapshot IDs and receipt-only entries, keeps external text and URLs inert", () => {
  const collect = vi.fn();
  const input = task();
  input.snapshot.events.push(
    { kind: "state", id: null, name: null, text: "<img src='https://invalid.example/a'>" },
    { kind: "progress", id: null, name: "build\u202e", text: "building" },
  );
  const { container } = render(<ExternalResult task={input} collect={collect} />);
  for (const text of ["remote", "context", "thread", "run", "receipt", "상태", "진행", "build\\u{202e}"]) {
    expect(screen.getByText(text)).toBeVisible();
  }
  expect(screen.queryByRole("checkbox", { name: "사용자 1 선택" })).toBeNull();
  expect(screen.getByText("https://invalid.example/test")).toBeVisible();
  expect(screen.getByText("<img src='https://invalid.example/a'>")).toBeVisible();
  expect(container.querySelector("img, a, iframe, object, video, audio")).toBeNull();
  expect(button(take)).toBeDisabled();
  expect(collect).not.toHaveBeenCalled();
});

test("collects only checked occurrences in source order once, with independent clearing", () => {
  const collect = vi.fn();
  render(<ExternalResult task={task()} collect={collect} />);
  fireEvent.click(check("도구 호출 2 선택"));
  fireEvent.click(button("선택 해제"));
  expect(check("도구 호출 2 선택")).not.toBeChecked();
  fireEvent.click(check("산출물 2 선택"));
  fireEvent.click(check("답변 4 선택"));
  fireEvent.click(check("도구 결과 3 선택"));
  const submit = button(take);
  collect.mockImplementationOnce(() => fireEvent.click(submit));
  fireEvent.click(submit);
  expect(collect.mock.calls).toEqual([["tool output\n\nanswer text\n\nreport text"]]);
  expect(button(take)).toBeDisabled();
  expect(check("산출물 2 선택")).not.toBeChecked();
  fireEvent.click(check("도구 호출 2 선택"));
  fireEvent.click(button(take));
  expect(collect).toHaveBeenLastCalledWith("arguments");
});

test("a changed event, new receipt or different connection invalidates a selection even at the same position", () => {
  const collect = vi.fn();
  const view = (data: ExternalTask) => <ExternalResult task={data} collect={collect} />;
  const { rerender } = render(view(task()));
  const changed = task();
  changed.snapshot.events[3]!.text = "changed now";
  fireEvent.click(check("답변 4 선택"));
  rerender(view(task()));
  expect(check("답변 4 선택")).toBeChecked();
  rerender(view(changed));
  expect(check("답변 4 선택")).not.toBeChecked();
  fireEvent.click(check("산출물 1 선택"));
  rerender(view({ ...changed, header: { ...changed.header, update: 2 } }));
  expect(button(take)).toBeDisabled();
  fireEvent.click(check("산출물 1 선택"));
  rerender(view({ ...changed, header: { ...changed.header, update: 2, connection: "other" } }));
  expect(button(take)).toBeDisabled();
  expect(collect).not.toHaveBeenCalled();
});

test("long bodies can be read and folded without shortening the selected text", () => {
  const text = "긴 본문".repeat(2400) + "끝부분";
  const collect = vi.fn();
  const input = task({ events: [{ kind: "answer", name: null, id: null, text }], artifacts: [] });
  render(<ExternalResult task={input} collect={collect} />);
  expect(screen.queryByText(/끝부분/)).toBeNull();
  fireEvent.click(button("답변 1 전체 보기"));
  expect(screen.getByText(/끝부분/)).toBeVisible();
  expect(button("답변 1 접기")).toHaveAttribute("aria-expanded", "true");
  fireEvent.click(button("답변 1 접기"));
  fireEvent.click(check("답변 1 선택"));
  fireEvent.click(button(take));
  expect(collect).toHaveBeenCalledWith(text);
});

test("A2UI artifacts keep the source and open the existing view-only surface without writing", async () => {
  const text = JSON.stringify({
    version: "1.0",
    createSurface: {
      surfaceId: "result",
      catalogId: CATALOG.devbox,
      components: [{ id: "root", component: "Title", text: "결과 확인" }],
    },
  });
  const data = task({ artifacts: [{ name: "surface", mime: "application/a2ui+json", text }] });
  const collect = vi.fn();
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <ExternalResult task={data} collect={collect} />
    </RpcProvider>,
  );
  expect(screen.getByText(text)).toBeVisible();
  fireEvent.click(button("구조화된 결과 열기"));
  const dialog = within(await screen.findByRole("dialog", { name: "구조화된 결과" }, { timeout: 5000 }));
  expect(dialog.getByRole("heading", { name: "결과 확인" })).toBeVisible();
  expect(dialog.getByText(/보기 전용입니다/)).toBeVisible();
  expect(dialog.queryByRole("button", { name: /초안|미리 보기/ })).toBeNull();
  fireEvent.click(dialog.getByRole("button", { name: "닫기" }));
  expect(screen.getByText(text)).toBeVisible();
  expect(collect).not.toHaveBeenCalled();
  expect(wire.sent.filter((msg) => msg.type === "request")).toHaveLength(0);
}, 10000);
