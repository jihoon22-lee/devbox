import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test, vi } from "vitest";
import { RpcError } from "../../rpc/client";
import { RpcProvider } from "../../rpc/RpcProvider";
import { InsertSummary } from "./InsertSummary";
import { NotesWire } from "./test-wire";

afterEach(cleanup);

test("today's summary calls the daemon once while pending and opens the returned daily path", async () => {
  const wire = new NotesWire();
  let finish!: (value: unknown) => void;
  wire.handlers["notes.insert_summary"] = () =>
    new Promise((resolve) => {
      finish = resolve;
    });
  const open = vi.fn();
  render(
    <RpcProvider client={wire.client}>
      <InsertSummary onOpen={open} />
    </RpcProvider>,
  );
  const button = await screen.findByRole("button", { name: "오늘 일일 노트에 활동 넣기" });
  await waitFor(() => expect(button).toBeEnabled());
  await userEvent.click(button);
  expect(button).toBeDisabled();
  expect(wire.requests("notes.insert_summary")).toEqual([{ date: null }]);
  expect(open).not.toHaveBeenCalled();
  finish({ path: "daily/2026-10-24.md", rev: { hash: "fixture", mtimeNs: 1, size: 10 } });
  await waitFor(() => expect(open).toHaveBeenCalledWith("daily/2026-10-24.md"));
  expect(button).toBeEnabled();
});

test("failure stays visible, preserves the selected note and allows retry", async () => {
  const wire = new NotesWire();
  wire.handlers["notes.insert_summary"] = () => {
    throw new RpcError("notes.busy");
  };
  const open = vi.fn();
  render(
    <RpcProvider client={wire.client}>
      <InsertSummary onOpen={open} />
    </RpcProvider>,
  );
  const button = await screen.findByRole("button", { name: "오늘 일일 노트에 활동 넣기" });
  await waitFor(() => expect(button).toBeEnabled());
  await userEvent.click(button);
  expect(await screen.findByRole("alert")).toHaveTextContent(/./);
  expect(open).not.toHaveBeenCalled();
  expect(button).toBeEnabled();
});

test("a summary refused because notes are off says how to turn them back on", async () => {
  const wire = new NotesWire();
  wire.handlers["notes.insert_summary"] = () => {
    throw new RpcError("notes.disabled");
  };
  render(
    <RpcProvider client={wire.client}>
      <InsertSummary onOpen={vi.fn()} />
    </RpcProvider>,
  );
  const button = await screen.findByRole("button", { name: "오늘 일일 노트에 활동 넣기" });
  await waitFor(() => expect(button).toBeEnabled());
  await userEvent.click(button);
  const alert = await screen.findByRole("alert");
  expect(alert).toHaveTextContent("노트 설정을 읽지 못해 노트를 껐습니다.");
  expect(alert).toHaveTextContent("설정 → 앱 진단 → [다시 설정]을 눌러 주세요.");
});

test("a summary that failed unexpectedly shows its diagnostic ID", async () => {
  const wire = new NotesWire();
  wire.handlers["notes.insert_summary"] = () => {
    throw new RpcError("internal", undefined, "diag-4");
  };
  render(
    <RpcProvider client={wire.client}>
      <InsertSummary onOpen={vi.fn()} />
    </RpcProvider>,
  );
  const button = await screen.findByRole("button", { name: "오늘 일일 노트에 활동 넣기" });
  await waitFor(() => expect(button).toBeEnabled());
  await userEvent.click(button);
  expect(await screen.findByRole("alert")).toHaveTextContent("· 진단 diag-4");
});
