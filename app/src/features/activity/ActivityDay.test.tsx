import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test, vi } from "vitest";
import { RpcProvider } from "../../rpc/RpcProvider";
import { useNoteSelection } from "../notes/selection";
import { NotesWire } from "../notes/test-wire";
import { ActivityView } from "./ActivityView";

const native = vi.hoisted(() => ({ invoke: vi.fn(), listen: vi.fn(async () => () => {}) }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: native.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: native.listen }));
afterEach(cleanup);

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
  useNoteSelection.setState({ path: undefined });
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
    created: false,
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
  expect(useNoteSelection.getState().path).toBe("daily/2026-10-24.md");
  await userEvent.click(screen.getByRole("button", { name: "이 날짜 요약 넣기" }));
  expect(wire.requests("notes.insert_summary")).toEqual([{ date: "2026-10-24" }]);
});
