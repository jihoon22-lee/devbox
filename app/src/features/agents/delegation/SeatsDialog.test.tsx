import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import { partsOf, useParts } from "../chat/parts/parts";
import { forgetWindow } from "../chat/submission";
import { answerMask, mount } from "../chat/test-composer";
import { useDrafts, useSending } from "../detail/drafts";
import { conversation } from "../test-fixtures";

const running = ["시험", "문서"].map((title, i) => ({
  id: "t" + i,
  title,
  closed: false,
  generation: 8,
  stop: { type: "turn", turn: "t" },
}));
beforeEach(() => {
  localStorage.clear();
  forgetWindow();
  useParts.setState({ parts: {} });
  useDrafts.setState({ text: {}, marks: {}, revisions: {} });
  useSending.setState({ keys: {} });
});
async function refused(code: string, detail: unknown) {
  const chat = await mount({ state: { features: { ...conversation("c").features, images: true } } });
  chat.type("이 글은 남아요");
  act(() =>
    useParts.getState().change("c", (now) => ({
      ...now,
      images: [{ id: "one", name: "one.png", size: 8, mime: "image/png" }],
      quotes: [
        {
          id: "q",
          source: { kind: "child", title: "검토", number: 1 },
          text: "가림",
          masked: 1,
          note: "지시",
          atMs: 1,
        },
      ],
    })),
  );
  const before = partsOf("c");
  chat.press();
  await answerMask(chat.wire);
  await chat.sent(1);
  const { wire } = chat;
  await act(async () =>
    wire.deliver({ type: "response", id: wire.request("agents.submit").id, error: { code, detail } }),
  );
  return {
    wire,
    kept: () => {
      expect(chat.text()).toBe("이 글은 남아요");
      expect(partsOf("c")).toEqual(before);
      expect(wire.requests("agents.submit")).toHaveLength(1);
    },
  };
}
test("a_full_seat_keeps_the_draft", async () => {
  const { wire, kept } = await refused("agents.seats_full", { limit: 2, running });
  expect(await screen.findByRole("dialog")).toHaveTextContent(
    "맡긴 작업은 함께 2개까지 실행합니다. 지금 실행 중: 시험, 문서",
  );
  expect(screen.getByRole("button", { name: "취소" })).toHaveFocus();
  fireEvent.click(screen.getByRole("button", { name: "시험 중단" }));
  await waitFor(() => expect(wire.request("agents.conversation").params).toEqual({ id: "t0" }));
  await act(async () =>
    wire.reply(
      "agents.conversation",
      conversation("t0", {
        generation: 8,
        delegatedBy: { id: "p", title: "부모", closed: false },
        turn: { id: "t", by: "user", startedMs: 1 },
      }),
    ),
  );
  await waitFor(() =>
    expect(wire.request("agents.interrupt").params).toEqual({
      id: "t0",
      generation: 8,
      what: { type: "turn", turn: "t" },
    }),
  );
  await act(async () => wire.reply("agents.interrupt", {}));
  expect(screen.queryByRole("dialog")).toBeNull();
  kept();
});
test("simultaneous tasks from separate branches with equal titles are distinguishable when stopped", async () => {
  const children = running.map((task) => ({ ...task, title: "검토 · 1번", id: "legacy-1-" + task.id }));
  const { wire, kept } = await refused("agents.seats_full", { limit: 2, running: children });
  const modal = await screen.findByRole("dialog");
  expect(modal).toHaveTextContent("검토 · 1번 · legacy-1-t0, 검토 · 1번 · legacy-1-t1");
  fireEvent.click(screen.getByRole("button", { name: "검토 · 1번 · legacy-1-t1 중단" }));
  await waitFor(() => expect(wire.request("agents.conversation").params).toEqual({ id: "legacy-1-t1" }));
  await act(async () =>
    wire.reply(
      "agents.conversation",
      conversation("legacy-1-t1", {
        generation: 8,
        delegatedBy: { id: "p2", title: "둘째", closed: false },
        turn: { id: "t", by: "user", startedMs: 1 },
      }),
    ),
  );
  await waitFor(() => expect(wire.request("agents.interrupt").params).toMatchObject({ id: "legacy-1-t1" }));
  await act(async () => wire.reply("agents.interrupt", {}));
  kept();
});

test("a changed instruction is withdrawn even if the change races the stop", async () => {
  const what = { type: "instruction", instruction: "old" };
  const { wire, kept } = await refused("agents.seats_full", { limit: 2, running: [{ ...running[0], stop: what }] });
  const stop = await screen.findByRole("button", { name: "시험 중단" });
  fireEvent.click(stop);
  await waitFor(() => expect(wire.requests("agents.conversation")).toHaveLength(1));
  await act(async () =>
    wire.reply(
      "agents.conversation",
      conversation("t0", {
        generation: 8,
        delegatedBy: { id: "p", title: "부모", closed: false },
        sending: 1,
      }),
    ),
  );
  await waitFor(() => expect(wire.request("agents.interrupt").params).toEqual({ id: "t0", generation: 8, what }));
  await act(async () =>
    wire.deliver({
      type: "response",
      id: wire.request("agents.interrupt").id,
      error: { code: "agents.turn_over", detail: {} },
    }),
  );
  expect(await screen.findByRole("alert")).toHaveTextContent(/바뀌/);
  expect(stop).toHaveAttribute("aria-disabled", "true");
  kept();
});
test("a_shared_folder_keeps_the_draft", async () => {
  const { kept } = await refused("agents.folder_shared", { task: running[0] });
  expect(await screen.findByText(/시험 작업이 같은 폴더에서 실행 중입니다/)).toBeInTheDocument();
  expect(screen.queryByRole("dialog")).toBeNull();
  kept();
});

test("a reserved seat without a task cannot be interrupted", async () => {
  const { wire, kept } = await refused("agents.seats_full", {
    limit: 2,
    running: [running[0], { id: "", title: "", closed: false }],
  });
  expect(await screen.findByRole("dialog")).toHaveTextContent("시험, 준비하는 중");
  expect(screen.getAllByRole("button", { name: /중단$/ })).toHaveLength(1);
  await act(async () => fireEvent.click(screen.getByRole("button", { name: "취소" })));
  expect(wire.requests("agents.interrupt")).toHaveLength(0);
  kept();
});

test.each(["reopened", "idle", "next turn"])("reviewed seat cannot stop a %s child", async (state) => {
  const { wire, kept } = await refused("agents.seats_full", { limit: 2, running });
  const stop = await screen.findByRole("button", { name: "시험 중단" });
  stop.focus();
  fireEvent.click(stop);
  await waitFor(() => expect(wire.requests("agents.conversation")).toHaveLength(1));
  await act(async () =>
    wire.reply(
      "agents.conversation",
      conversation("t0", {
        generation: state === "reopened" ? 9 : 8,
        delegatedBy: { id: "p", title: "부모", closed: false },
        turn: state === "idle" ? null : { id: "new", by: "user", startedMs: 1 },
      }),
    ),
  );
  expect(wire.requests("agents.interrupt")).toHaveLength(0);
  expect(await screen.findByRole("alert")).toHaveTextContent(/바뀌/);
  expect(stop).toHaveAttribute("aria-disabled", "true");
  kept();
});
