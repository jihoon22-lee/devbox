import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test, vi } from "vitest";
import { RpcProvider } from "../../rpc/RpcProvider";
import { resetWorkbench } from "../../workbench/store";
import { useNoteViews } from "../notes/noteViews";
import { noteSelection } from "../notes/test-selection";
import { NotesWire } from "../notes/test-wire";
import { ActivityView } from "./ActivityView";

const native = vi.hoisted(() => ({ invoke: vi.fn(), listen: vi.fn(async () => () => {}) }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: native.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: native.listen }));
afterEach(cleanup);

function activity() {
  const wire = new NotesWire();
  let revision = "1";
  const totals = (period: string) => ({
    rev: revision,
    apps: [{ app: `${period}-${revision}`, ms: 60000 }],
    projects: [],
  });
  wire.handlers["activity.status"] = () => ({ rev: "1", state: "ok", pending: 0, dropped: 0, lastError: null });
  wire.handlers["activity.day"] = ({ date }) => ({ ...totals("day"), date, totalMs: 60000, titles: [], hours: [] });
  wire.handlers["activity.range"] = () => ({ ...totals("week"), days: [] });
  native.invoke.mockResolvedValue({ consent: true, paused: false, legacyKnowledge: false });
  const host = (open: boolean) => <RpcProvider client={wire.client}>{open && <ActivityView />}</RpcProvider>;
  const view = render(host(true));
  return {
    wire,
    show: (open: boolean) => view.rerender(host(open)),
    change: async (rev: string) => {
      revision = rev;
      await act(async () => wire.emit("activity.changed", { rev }, rev));
    },
  };
}

test.each(["일", "주"])(
  "an update while viewing %s invalidates the other activity tab without background requests",
  async (active) => {
    const { wire, change } = activity();
    const select = (name: string) => userEvent.click(screen.getByRole("tab", { name }));
    await screen.findByText("day-1");
    await select("주");
    await screen.findByText("week-1");
    if (active === "일") await select("일");
    await change("2");
    await screen.findByText(active === "일" ? "day-2" : "week-2");
    const other = active === "일" ? "activity.range" : "activity.day";
    expect(wire.requests(other)).toHaveLength(1);
    await select(active === "일" ? "주" : "일");
    await screen.findByText(active === "일" ? "week-2" : "day-2");
    await change("2");
    await select(active);
    expect(wire.requests("activity.range")).toHaveLength(2);
    expect(wire.requests("activity.day")).toHaveLength(2);
  },
);

test("a change while away from the activity view is reflected on immediate return", async () => {
  const { show, change } = activity();
  await screen.findByText("day-1");
  show(false);
  await change("2");
  show(true);
  expect(await screen.findByText("day-2")).toBeVisible();
});

test("later changes reach cached dates and a cancelled day response cannot overwrite the next revision", async () => {
  const { wire, change } = activity();
  await screen.findByText("day-1");
  const input = screen.getByLabelText("활동 날짜") as HTMLInputElement;
  const first = input.value;
  const load = wire.handlers["activity.day"]!;
  let release!: () => void;
  wire.handlers["activity.day"] = (params) => {
    const data = load(params);
    return new Promise((resolve) => {
      release = () => resolve(data);
    });
  };
  fireEvent.change(input, { target: { value: "2020-01-02" } });
  expect(wire.requests("activity.day")).toHaveLength(2);
  wire.handlers["activity.day"] = load;
  await change("2");
  await screen.findByText("day-2");
  await act(async () => release());
  expect(screen.queryByText("day-1")).toBeNull();
  fireEvent.change(input, { target: { value: first } });
  await screen.findByText("day-2");
  expect(wire.requests("activity.day")).toHaveLength(4);
});

test("late_day_response_does_not_override_tracking_status", async () => {
  const wire = new NotesWire();
  let day!: (v: unknown) => void;
  wire.handlers["activity.day"] = () =>
    new Promise((r) => {
      day = r;
    });
  wire.handlers["activity.status"] = () => ({ rev: "1", state: "ok", pending: 0, dropped: 0, lastError: null });
  native.invoke.mockImplementation(async (method: string) => ({
    consent: true,
    paused: method === "activity_state",
    legacyKnowledge: false,
  }));
  render(
    <RpcProvider client={wire.client}>
      <ActivityView />
    </RpcProvider>,
  );
  await userEvent.click(await screen.findByRole("button", { name: "다시 시작" }));
  expect(await screen.findByRole("button", { name: "일시중지" })).toBeVisible();
  await act(async () =>
    day({ rev: "99", date: "2026-10-24", totalMs: 60000, apps: [], projects: [], titles: [], hours: [] }),
  );
  expect(screen.getByRole("button", { name: "일시중지" })).toBeVisible();
});

test("activity view opens selected date daily note and inserts selected date summary", async () => {
  resetWorkbench();
  useNoteViews.setState({ modes: {}, last: "read" });
  const wire = new NotesWire();
  wire.handlers["activity.status"] = () => ({ rev: "1", state: "ok", pending: 0, dropped: 0, lastError: null });
  wire.handlers["activity.day"] = () => ({
    rev: "1",
    date: "2026-10-24",
    totalMs: 0,
    apps: [],
    projects: [],
    titles: [],
    hours: [],
  });
  wire.handlers["notes.daily"] = (params) => ({
    path: `daily/${(params as { date: string }).date}.md`,
    created: true,
  });
  wire.handlers["notes.insert_summary"] = (params) => ({
    path: `daily/${(params as { date: string }).date}.md`,
    created: false,
    rev: "2",
  });
  native.invoke.mockResolvedValue({ consent: true, paused: false, legacyKnowledge: false });
  render(
    <RpcProvider client={wire.client}>
      <ActivityView />
    </RpcProvider>,
  );
  const input = await screen.findByLabelText("활동 날짜");
  fireEvent.change(input, { target: { value: "2026-10-24" } });
  await userEvent.click(screen.getByRole("button", { name: "이 날짜 기록 열기" }));
  expect(wire.requests("notes.daily")).toEqual([{ date: "2026-10-24" }]);
  expect(noteSelection().path).toBe("daily/2026-10-24.md");
  // It was just made: it opens to be written.
  expect(useNoteViews.getState().modes["daily/2026-10-24.md"]).toBe("edit");
  await userEvent.click(screen.getByRole("button", { name: "이 날짜 요약 넣기" }));
  expect(wire.requests("notes.insert_summary")).toEqual([{ date: "2026-10-24" }]);
});
