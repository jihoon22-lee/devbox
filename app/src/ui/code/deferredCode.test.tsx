import { act, fireEvent, render, screen } from "@testing-library/react";
import { expect, test, vi } from "vitest";
import { ReceivedDetail } from "../../features/tools/webhooks/ReceivedDetail";
import type { WebhookReceivedDetail } from "../../rpc/gen/rpc";

const pending = vi.hoisted(() => {
  let release!: () => void;
  const ready = new Promise<void>((resolve) => {
    release = resolve;
  });
  return { ready, release, started: false, draws: vi.fn() };
});
vi.mock("./CodeView", async () => {
  if (pending.started) await pending.ready;
  return {
    CodeView: ({ value, readOnly }: { value: string; readOnly?: boolean }) => {
      pending.draws(value, readOnly);
      return <pre>{value}</pre>;
    },
  };
});

function body(id: string): WebhookReceivedDetail {
  return {
    received: { id, listenerId: "l", method: "POST", path: "/hook", sizeBytes: id.length, atMs: 1, truncated: false },
    query: "",
    headers: [],
    bodyBase64: btoa(id),
    previewTruncated: false,
  };
}

test("the first preview uses the current body without taking focus or acting on unseen text", async () => {
  const replay = vi.fn();
  const save = vi.fn();
  const detail = (id: string) => (
    <ReceivedDetail detail={body(id)} onReplay={() => replay(id)} onFixture={(name) => save(id, name)} />
  );
  pending.started = true;
  const view = render(detail("old"));
  const input = screen.getByLabelText("fixture 이름");
  input.focus();
  fireEvent.change(input, { target: { value: "sample" } });
  const open = screen.getByRole("button", { name: "API 요청으로 열기" });
  const fixture = screen.getByRole("button", { name: "fixture 저장" });
  expect(open).toBeDisabled();
  expect(fixture).toBeDisabled();
  fireEvent.click(open);
  fireEvent.click(fixture);
  view.rerender(detail("current"));
  await act(async () => {
    pending.release();
    await vi.dynamicImportSettled();
  });
  expect(await screen.findByText("current")).toBeVisible();
  expect(pending.draws).not.toHaveBeenCalledWith("old", true);
  expect(pending.draws).toHaveBeenCalledWith("current", true);
  expect(input).toHaveFocus();
  expect(replay).not.toHaveBeenCalled();
  expect(save).not.toHaveBeenCalled();
  fireEvent.click(fixture);
  expect(save).toHaveBeenCalledExactlyOnceWith("current", "sample");
  fireEvent.click(open);
  expect(replay).toHaveBeenCalledExactlyOnceWith("current");
});
