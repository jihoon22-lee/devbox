import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { ApiBackendProvider } from "./api/backend";
import { FakeBackend } from "./api/test-backend";
import { ToolsPane } from "./ToolsPane";
import { useToolsView } from "./toolsView";

const loading = vi.hoisted(() => {
  let fail!: (error: Error) => void;
  let finish!: () => void;
  const first = new Promise<never>((_, reject) => {
    fail = reject;
  });
  const second = new Promise<void>((done) => {
    finish = done;
  });
  return { next: vi.fn().mockReturnValueOnce(first).mockReturnValue(second), fail, finish };
});
vi.mock("./api/ApiWorkspace", () => ({ ApiWorkspace: () => null }));
vi.mock("../../ui/deferredScreen", async (load) => {
  const actual = await load<typeof import("../../ui/deferredScreen")>();
  return {
    ...actual,
    deferredLoad: (read: () => Promise<object>) =>
      actual.deferredLoad(async () => {
        await loading.next();
        return read();
      }),
  };
});

afterEach(cleanup);

it("opens one cancellable import dialog before loading and keeps the file through a retry and dismissal", async () => {
  const backend = new FakeBackend();
  const open = () => useToolsView.getState().show({ view: "api", tool: "import" });
  open();
  render(
    <ApiBackendProvider backend={backend}>
      <ToolsPane />
      <input aria-label="다른 칸" />
    </ApiBackendProvider>,
  );
  const dialog = screen.getByRole("dialog", { name: "가져오기" });
  const body = within(dialog);
  expect(body.getByRole("status")).toHaveTextContent("불러오는 중");
  expect(loading.next).toHaveBeenCalledOnce();
  const value = "curl https://example.invalid/resource";
  const selected = { name: "my-request.txt", text: async () => value };
  await act(async () => {
    fireEvent.change(body.getByLabelText("파일에서 읽기"), { target: { files: [selected] } });
  });
  expect(body.getByLabelText("가져올 내용")).toHaveValue(value);
  expect(body.getByRole("button", { name: "미리보기" })).toBeDisabled();
  await act(async () => loading.fail(new Error("private loader failure")));
  expect(dialog).not.toHaveTextContent("private loader failure");
  fireEvent.click(body.getByRole("button", { name: "다시 시도" }));
  expect(loading.next).toHaveBeenCalledTimes(2);
  expect(screen.getByRole("dialog", { name: "가져오기" })).toBe(dialog);
  expect(body.getByLabelText("가져올 내용")).toHaveValue(value);
  fireEvent.keyDown(dialog, { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  const other = screen.getByLabelText("다른 칸");
  other.focus();
  fireEvent.change(other, { target: { value: "새 글" } });
  await act(async () => {
    loading.finish();
    await import("./api/importPlan");
  });
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(other).toHaveFocus();
  expect(other).toHaveValue("새 글");
  act(open);
  expect(screen.getByLabelText("가져올 내용")).toHaveValue(value);
  const preview = screen.getByRole("button", { name: "미리보기" });
  await waitFor(() => expect(preview).toBeEnabled());
  fireEvent.click(preview);
  expect(screen.getByRole("list", { name: "만들 파일" })).toBeVisible();
  expect(backend.write).not.toHaveBeenCalled();
});
