import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { RpcProvider } from "../../rpc/RpcProvider";
import { Button, Dialog } from "../../ui";
import { markDeleted, useDeleted } from "../agents/history/deleted";
import { snapshot, WorkspaceWire } from "./fixtures";
import { WorkspaceDialog } from "./WorkspaceDialog";

// The real comparison's own Git and trace reads are tested separately. Exercise its modal lifetime here.
vi.mock("../agents/compare/CompareDialog", () => ({
  CompareDialog: ({ ids, close, onNavigate }: { ids: string[]; close(): void; onNavigate?(): void }) => (
    <Dialog
      open
      title="작업 결과 비교"
      onOpenChange={(open) => {
        if (!open) close();
      }}
    >
      <input aria-label="기여 편집" defaultValue={ids.join(",")} />
      <Button onClick={close}>비교만 닫기</Button>
      <Button
        onClick={() => {
          close();
          onNavigate?.();
        }}
      >
        인계 완료
      </Button>
    </Dialog>
  ),
}));

const button = (name: string) => screen.getByRole("button", { name });
async function setup() {
  const wire = new WorkspaceWire();
  wire.status = snapshot(2, true);
  const close = vi.fn();
  render(
    <RpcProvider client={wire.client}>
      <WorkspaceDialog close={close} />
    </RpcProvider>,
  );
  fireEvent.click(await screen.findByRole("button", { name: "연동 열기" }));
  await waitFor(() => expect(button("devbox 결과 비교")).toBeEnabled());
  return { wire, close };
}

test("refetch and a changed workspace token do not unmount comparison edits, and navigation closes both dialogs", async () => {
  const { wire, close } = await setup();
  fireEvent.click(button("devbox 결과 비교"));
  const draft = await screen.findByRole("textbox", { name: "기여 편집" });
  expect(draft).toHaveValue("t1");
  fireEvent.change(draft, { target: { value: "기여 수정" } });
  wire.holdStatus = true;
  const before = wire.requests("workspaces.status").length;
  const changed = { ...snapshot(2, true), rev: "3", expect: "other" };
  await act(async () => wire.change(changed));
  await waitFor(() => expect(wire.requests("workspaces.status")).toHaveLength(before + 1));
  expect(draft).toBeVisible();
  await act(async () => wire.reply("workspaces.status", changed));
  expect(screen.getByRole("textbox", { name: "기여 편집" })).toHaveValue("기여 수정");
  fireEvent.click(button("비교만 닫기"));
  expect(close).not.toHaveBeenCalled();
  await waitFor(() => expect(button("devbox 결과 비교")).toBeEnabled());
  fireEvent.click(button("devbox 결과 비교"));
  fireEvent.click(await screen.findByRole("button", { name: "인계 완료" }));
  expect(close).toHaveBeenCalledOnce();
});

test("a refresh disables the existing trigger and an erased task cannot be reopened", async () => {
  const { wire } = await setup();
  const trigger = button("devbox 결과 비교");
  wire.holdStatus = true;
  fireEvent.click(button("다시 확인"));
  await waitFor(() => expect(trigger).toBeDisabled());
  expect(trigger).toBeVisible();
  await act(async () => wire.reply("workspaces.status", wire.status));
  await waitFor(() => expect(trigger).toBeEnabled());
  const previous = useDeleted.getState();
  try {
    act(() => markDeleted(["t1"]));
    expect(screen.queryByRole("button", { name: "devbox 결과 비교" })).toBeNull();
    expect(screen.queryByRole("button", { name: "devbox 작업 열기" })).toBeNull();
  } finally {
    act(() => useDeleted.setState(previous, true));
  }
});
