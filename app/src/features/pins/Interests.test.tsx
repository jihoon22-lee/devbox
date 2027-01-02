import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { RpcProvider } from "../../rpc/RpcProvider";
import { ProjectWire } from "../projects/test-wire";
import { InterestProvider, Interests, useInterestItems } from "./Interests";

const note = { kind: "note", id: "journal.md" };
const base = {
  target: note,
  label: "작업 기록",
  version: "saved",
  seenMs: 1,
  missing: false,
  incomplete: false,
  filesPending: false,
  expect: null,
};
const changes = [{ kind: "note", label: "문서 내용", source: null, token: "changed" }];
const page = { rev: "17", atMs: 10, items: [{ ...base, changes }] };
function Choices() {
  const choose = useInterestItems();
  return (
    <>
      {choose({ kind: "agent", id: "task" }).map((option) => (
        <button type="button" key={option.label} disabled={option.disabled} onClick={option.onSelect}>
          {option.label}
        </button>
      ))}
    </>
  );
}
async function mount() {
  const wire = new ProjectWire();
  const view = render(
    <RpcProvider client={wire.client}>
      <InterestProvider>
        <Choices />
        <Interests />
      </InterestProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.pins")).toHaveLength(1));
  return { wire, view };
}
async function initialNote(wire: ProjectWire, data: typeof page) {
  await act(async () => wire.reply("agents.pins", data));
  await waitFor(() => expect(wire.requests("agents.pins")).toHaveLength(2));
  expect(wire.sent.filter((m) => m.topic === "runtime.changed")).toHaveLength(0);
  await act(async () => wire.reply("agents.pins", data));
  await waitFor(() => expect(screen.getByRole("button", { name: "관심 대상에 고정" })).toBeEnabled());
}
afterEach(() => {
  cleanup();
  localStorage.clear();
});
test("only an explicitly opened pin requests file details, and the reviewed snapshot is sent back", async () => {
  const { wire } = await mount();
  await initialNote(wire, page);
  const open = await screen.findByRole("button", { name: "작업 기록 변경 보기" });
  expect(wire.requests("agents.pin_detail")).toHaveLength(0);
  fireEvent.click(open);
  await waitFor(() => expect(wire.request("agents.pin_detail").params).toEqual(note));
  await act(async () => wire.reply("agents.pin_detail", { ...base, changes, expect: "observed" }));
  fireEvent.click(await screen.findByRole("button", { name: "여기까지 확인" }));
  await waitFor(() =>
    expect(wire.request("agents.change_pin").params).toEqual({
      action: "seen",
      target: note,
      version: "saved",
      expect: "observed",
    }),
  );
  expect(wire.requests("agents.submit")).toHaveLength(0);
});
test("freshness gates changes, and a restored preview has neither actions nor a note body", async () => {
  const { wire, view } = await mount();
  await initialNote(wire, page);
  await screen.findByRole("button", { name: "작업 기록 변경 보기" });
  expect(screen.getByRole("button", { name: "관심 대상에 고정" })).toBeEnabled();
  await act(async () => wire.close());
  expect(screen.getByRole("button", { name: "관심 대상에 고정" })).toBeDisabled();
  expect(screen.queryByRole("button", { name: "작업 기록 변경 보기" })).toBeNull();
  view.unmount();
  const { wire: second } = await mount();
  expect(await screen.findByText(/고정 1개.*변경 1건/)).toBeVisible();
  expect(screen.queryByText("문서 내용")).toBeNull();
  expect(second.requests("agents.change_pin")).toHaveLength(0);
});
test("pinning an agent sends just a typed target, never an approval", async () => {
  const { wire } = await mount();
  await act(async () => wire.reply("agents.pins", { rev: "1", atMs: 30, items: [] }));
  const add = screen.getByRole("button", { name: "관심 대상에 고정" });
  await waitFor(() => expect(add).toBeEnabled());
  fireEvent.click(add);
  await waitFor(() =>
    expect(wire.request("agents.change_pin").params).toEqual({ action: "add", target: { kind: "task", id: "task" } }),
  );
});

test("a separate note index refreshes even when the task database revision is unchanged", async () => {
  const { wire } = await mount();
  await initialNote(wire, { ...page, items: [{ ...base, changes: [] }] });
  await screen.findByRole("button", { name: "작업 기록 변경 보기" });
  await waitFor(() => expect(wire.sent.some((m) => m.topic === "notes.changed")).toBe(true));
  const sub = wire.sent.findLast((m) => m.topic === "notes.changed")!;
  const prior = wire.requests("agents.pins").length;
  await act(async () =>
    wire.deliver({
      type: "event",
      subId: sub.id,
      rev: "1",
      payload: { rev: "1", paths: ["journal.md"], databases: false },
    }),
  );
  await waitFor(() => expect(wire.requests("agents.pins").length).toBeGreaterThan(prior), { timeout: 3000 });
  await act(async () => wire.reply("agents.pins", page));
  expect(await screen.findByText("노트 수정")).toBeVisible();
});
