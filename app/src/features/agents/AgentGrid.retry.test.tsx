import { act, cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { AgentGrid } from "./AgentGrid";
import { task } from "./test-fixtures";

const { attempt } = vi.hoisted(() => ({ attempt: vi.fn() }));
vi.mock("../terminal/TerminalView", () => ({
  get TerminalView() {
    attempt();
    if (attempt.mock.calls.length === 1) throw new Error("private import failure");
    return ({ id }: { id: string }) => <p>preview-{id}</p>;
  },
}));
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

test("one keyboard-accessible retry outside the inert previews restores the whole grid", async () => {
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
  const tasks = ["a", "b", "c"].map((id) => ({ ...task(id), terminalId: id }));
  render(<AgentGrid tasks={tasks} onOpen={() => {}} />);
  await act(async () => vi.dynamicImportSettled());
  const retry = screen.getByRole("button", { name: "터미널 미리보기 다시 시도" });
  expect(retry.closest("[inert]")).toBeNull();
  expect(document.body).not.toHaveTextContent("private import failure");
  expect(document.querySelectorAll("[inert] button")).toHaveLength(0);
  expect(attempt).toHaveBeenCalledOnce();
  retry.focus();
  await userEvent.keyboard("{Enter}");
  await screen.findByText("preview-c");
  expect(screen.getAllByText(/^preview-/)).toHaveLength(3);
  expect(screen.queryByRole("alert")).toBeNull();
  expect(attempt).toHaveBeenCalledTimes(2);
});
