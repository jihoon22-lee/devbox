import { act, cleanup, fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { AgentHistoryFound, AgentHistoryPage } from "../../../rpc/gen/rpc";
import { activePane } from "../../../workbench/layout";
import { openTarget } from "../../../workbench/open";
import { resetWorkbench, useWorkbench } from "../../../workbench/store";
import { useCurrentProject } from "../../projects/store";
import { sizedList } from "../chat/testing";
import { forgetJump, jumpTo } from "../chat/useJumpTo";
import { renderAgents } from "../test-panes";
import { entry, historyOf, page } from "./test-history";

vi.mock("../chat/useJumpTo", async (original) => {
  const real = await original<typeof import("../chat/useJumpTo")>();
  return { ...real, jumpTo: vi.fn(real.jumpTo), forgetJump: vi.fn(real.forgetJump) };
});

const TITLE = "지난 대화";
const FILLING = "지난 대화를 준비하는 중이라 아직 찾지 못한 것이 있을 수 있습니다.";
const NOT_FOUND = "맞는 지난 대화가 없습니다. 명령과 도구의 출력은 찾지 않습니다.";
const NOTHING = "끝낸 에이전트 작업이 여기에 모입니다.";

let list: ReturnType<typeof sizedList>;
beforeEach(() => {
  resetWorkbench();
  forgetJump();
  localStorage.clear();
  useCurrentProject.setState({ id: undefined });
  list = sizedList({ width: 800, height: 300, row: 54 });
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.unstubAllEnvs();
});

const show = () => act(async () => void openTarget({ kind: "page", name: "agents-history" }));
async function opened(first?: AgentHistoryPage) {
  const { wire } = await renderAgents([]);
  await show();
  const region = await screen.findByRole("region", { name: TITLE });
  const history = historyOf(wire);
  await history.asked(1);
  if (first) await history.reply(first);
  return {
    ...history,
    wire,
    region,
    words: () => within(region).getByRole<HTMLInputElement>("searchbox", { name: "찾는 말" }),
    ids: () =>
      [...screen.getByRole("region", { name: TITLE }).querySelectorAll<HTMLElement>("[data-history]")].map(
        (row) => row.dataset.history,
      ),
    said: () => within(screen.getByRole("region", { name: TITLE })).getByRole("status").textContent,
  };
}
const type = (field: HTMLElement, value: string) => fireEvent.change(field, { target: { value } });
const pass = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));

test("the words have the focus, and everything is listed before one is typed", async () => {
  const { words, params, ids } = await opened(page([entry("2"), entry("1")]));
  expect(document.activeElement).toBe(words());
  expect(params()).toEqual([{ text: "" }]);
  expect(ids()).toEqual(["2", "1"]);
});

test("one_question_after_typing", async () => {
  const { words, params, asked } = await opened(page([]));
  await userEvent.setup({ delay: 5 }).type(words(), "build");
  expect(params()).toHaveLength(1);
  await asked(2);
  expect(params()[1]).toEqual({ text: "build" });
});

test("a_composition_is_not_asked", async () => {
  const { words, params } = await opened(page([]));
  vi.useFakeTimers();
  const input = words();
  type(input, "비");
  await pass(60);
  fireEvent.compositionStart(input);
  for (const typed of ["빌", "빌ㄷ", "빌드"]) {
    type(input, typed);
    await pass(300);
  }
  expect(params()).toHaveLength(1);
  expect(words()).toBe(input);
  expect(input.value).toBe("빌드");
  fireEvent.compositionEnd(input, { data: "드" });
  await pass(60);
  expect(params()).toHaveLength(1);
  await pass(100);
  expect(params().slice(1)).toEqual([{ text: "빌드" }]);
});

test("a syllable that stays open is asked after a longer rest, and not again at its end", async () => {
  const { words, params, wire, ids } = await opened(page([]));
  vi.useFakeTimers();
  const input = words();
  const written = vi.spyOn(input, "value", "set");
  fireEvent.compositionStart(input);
  type(input, "빌드");
  await pass(390);
  expect(params()).toHaveLength(1);
  await pass(20);
  expect(params().slice(1)).toEqual([{ text: "빌드" }]);
  await act(async () => wire.reply("agents.history", page([entry("1")])));
  await pass(20);
  expect(ids()).toEqual(["1"]);
  // What is written into a box from outside ends the syllable.
  expect(words()).toBe(input);
  expect(written).not.toHaveBeenCalled();
  fireEvent.compositionEnd(input, { data: "드" });
  await pass(1000);
  expect(params()).toHaveLength(2);
});

test("three_empty_pages_say_different_things", async () => {
  const { words, reply, asked, said, ids, region } = await opened();
  expect(said()).toBe("지난 대화를 불러오는 중…");
  await reply(page([]));
  expect(said()).toBe(NOTHING);
  type(words(), "없는 말");
  await asked(2);
  // The new question has no answer yet.
  expect(said()).toBe(NOTHING);
  await reply(page([]));
  expect(said()).toBe(NOT_FOUND);
  type(words(), "준비");
  await asked(3);
  await reply(page([], { filling: true }));
  expect(said()).toBe(FILLING);
  type(words(), "준비 중");
  await asked(4);
  await reply(page([entry("1")], { filling: true }));
  expect(said()).toBe(FILLING);
  expect(ids()).toEqual(["1"]);
  type(words(), "");
  fireEvent.change(within(region).getByRole("combobox", { name: "도구 필터" }), { target: { value: "codex" } });
  await asked(5);
  await reply(page([]));
  // Nothing was searched for, and there may be others.
  expect(said()).toBe("맞는 지난 대화가 없습니다.");
});

test("a row says where, with what, when and why, and one line of what was found", async () => {
  vi.stubEnv("TZ", "Asia/Seoul");
  const closedMs = new Date(new Date().getFullYear(), 11, 23, 14, 20).getTime();
  const { words, reply, asked, ids } = await opened(
    page([
      entry("1", { title: "<b>굵게</b>\u202e뒤집기", closedMs, closedHow: "merged" }),
      entry("2", {
        title: "터미널 일",
        mode: "cli",
        profile: "codex",
        projectId: null,
        location: "directory",
        workdir: "/fixture/\u202edevbox",
        closedHow: null,
      }),
    ]),
  );
  const [first, second] = ids().map((id) => document.querySelector<HTMLElement>(`[data-history="${id}"]`)!);
  expect(first).toHaveTextContent("<b>굵게</b>\\u{202e}뒤집기 devbox · Claude Code · 12월 23일 14:20 · 병합함");
  expect(first!.querySelector("b, [data-found]")).toBeNull();
  expect(second).toHaveTextContent(/^터미널 일 .*\\u\{202e\}devbox · Codex 터미널 · .* · 닫힘$/);
  type(words(), "빌드");
  await asked(2);
  const text = "먼저 빌드 를\n고친 뒤 빌드";
  await reply(
    page([
      entry("1", {
        found: {
          part: "answer",
          text,
          ranges: [
            [3, 5],
            [13, 15],
          ],
          position: 7,
        },
      }),
      entry("2", { found: { part: "title", text: "<img src=x>빌드", ranges: [[11, 13]], position: null } }),
      entry("3", { found: { part: "instruction", text: "빌드", ranges: [[0, 2]], position: 1 } }),
    ]),
  );
  const found = [...document.querySelectorAll<HTMLElement>("[data-found]")];
  expect(found.map((each) => each.dataset.found)).toEqual(["answer", "title", "instruction"]);
  expect(found.map((each) => each.parentElement!.textContent)).toEqual([
    "답 먼저 빌드 를 고친 뒤 빌드",
    "제목 <img src=x>빌드",
    "지시 빌드",
  ]);
  expect([...found[0]!.querySelectorAll("mark")].map((mark) => mark.textContent)).toEqual(["빌드", "빌드"]);
  expect(document.querySelector("[data-found] img")).toBeNull();
});

test("tool, place and days are part of the question", async () => {
  vi.stubEnv("TZ", "Asia/Seoul");
  const { params, asked, region } = await opened(page([]));
  const field = within(region);
  fireEvent.change(field.getByRole("combobox", { name: "도구 필터" }), { target: { value: "codex" } });
  fireEvent.change(field.getByRole("combobox", { name: "위치 필터" }), { target: { value: "project:b" } });
  type(field.getByLabelText("처음 날"), "2026-12-01");
  type(field.getByLabelText("마지막 날"), "2026-12-23");
  await asked(2);
  expect(params()[1]).toEqual({
    text: "",
    profile: "codex",
    place: { kind: "project", projectId: "b" },
    fromMs: new Date(2026, 11, 1).getTime(),
    toMs: new Date(2026, 11, 24).getTime(),
  });
});

test("the rows of the question before are dimmed until the new ones are here", async () => {
  const { words, asked, reply, ids, region } = await opened(page([entry("1")]));
  const body = () => region.querySelector("[aria-busy]")!;
  expect(body()).toHaveAttribute("aria-busy", "false");
  type(words(), "가");
  await asked(2);
  expect(ids()).toEqual(["1"]);
  expect(body()).toHaveAttribute("aria-busy", "true");
  await reply(page([entry("2")]));
  expect(body()).toHaveAttribute("aria-busy", "false");
  expect(ids()).toEqual(["2"]);
});

test("the end of the list reads the next page, and a changed list stays where it was scrolled to", async () => {
  const rows = Array.from({ length: 60 }, (_, i) => entry(`${i}`));
  const { params, asked, reply, ids, say } = await opened(page(rows.slice(0, 30), { next: "c" }));
  const log = () => screen.getByRole("log", { name: TITLE });
  expect(ids()).toContain("5");
  await act(async () => {});
  expect(params()).toHaveLength(1);
  const scroll = (top: number) =>
    act(async () => {
      log().scrollTop = top;
      fireEvent.scroll(log());
    });
  await scroll(20 * 54);
  await asked(2);
  expect(params()[1]).toEqual({ text: "", cursor: "c" });
  await reply(page(rows.slice(30)));
  expect(log().scrollTop).toBe(20 * 54);
  await say("agents.changed");
  await asked(3);
  await reply(page([entry("new"), ...rows.slice(0, 29)], { next: "c" }));
  await asked(4);
  await reply(page(rows.slice(29)));
  // The row at the top is the same one.
  expect(log().scrollTop).toBe(21 * 54);
  await list.resized();
  expect(ids()).toContain("20");
  // Another question starts at its first row.
  type(screen.getByRole("searchbox", { name: "찾는 말" }), "가");
  await asked(5);
  await reply(
    page(
      rows
        .slice(0, 30)
        .map((row) => ({ ...row, found: { part: "title", text: "가", ranges: [], position: null } as const })),
    ),
  );
  expect(log().scrollTop).toBe(0);
});

test("a hidden tab comes back with its question and its place", async () => {
  const rows = Array.from({ length: 60 }, (_, i) => entry(`${i}`));
  const { words, asked, reply, params } = await opened(page([]));
  type(words(), "가");
  await asked(2);
  await reply(page(rows));
  const log = () => screen.getByRole("log", { name: TITLE });
  await act(async () => {
    log().scrollTop = 720;
    fireEvent.scroll(log());
  });
  await act(async () => void openTarget({ kind: "empty", id: "away" }));
  expect(screen.queryByRole("region", { name: TITLE })).toBeNull();
  await show();
  await asked(3);
  expect(params()[2]).toEqual({ text: "가" });
  expect(screen.getByRole<HTMLInputElement>("searchbox", { name: "찾는 말" }).value).toBe("가");
  await waitFor(() => expect(log().scrollTop).toBe(720));
});

test("a page that was not read says so where it is, with a way to try again", async () => {
  const { asked, reply, fail, ids, region } = await opened();
  await fail();
  expect(within(region).getByRole("alert")).toHaveTextContent("예상하지 못한 문제가 생겼습니다.");
  fireEvent.click(within(region).getByRole("button", { name: "다시 시도" }));
  await asked(2);
  await reply(page([entry("1")], { next: "c" }));
  expect(within(region).queryByRole("alert")).toBeNull();
  // One row does not fill the list: the next page is asked for at once.
  await asked(3);
  await fail();
  expect(ids()).toEqual(["1"]);
  expect(within(region).getByRole("alert")).toBeInTheDocument();
  fireEvent.click(within(region).getByRole("button", { name: "다시 시도" }));
  await asked(4);
  await reply(page([entry("2")]));
  expect(ids()).toEqual(["1", "2"]);
});

test("a press opens the task in the preview tab and says which row is meant", async () => {
  const [plain, found, titled] = ["a", "b", "c"].map((end) => `0123456789abcdef0123456789abcde${end}`);
  const { asked, reply } = await opened(page([entry(plain!)]));
  const press = (id: string) => fireEvent.click(document.querySelector<HTMLElement>(`[data-history="${id}"]`)!);
  const shown = () => activePane(useWorkbench.getState().layout);
  jumpTo("another", 1);
  vi.mocked(jumpTo).mockClear();
  press(plain!);
  expect(shown()).toEqual({ kind: "agent", id: plain });
  expect(useWorkbench.getState().layout.tabs.at(-1)!.preview).toBe(true);
  expect(jumpTo).not.toHaveBeenCalled();
  // The row that was meant before is not gone to any more.
  expect(forgetJump).toHaveBeenCalled();
  await show();
  type(screen.getByRole("searchbox", { name: "찾는 말" }), "가");
  await asked(3);
  const answer = { part: "answer", text: "가", ranges: [], position: 5001 } as AgentHistoryFound;
  await reply(
    page([entry(found!, { found: answer }), entry(titled!, { found: { ...answer, part: "title", position: null } })]),
  );
  press(found!);
  expect(jumpTo).toHaveBeenCalledExactlyOnceWith(found, 5001);
  expect(shown()).toEqual({ kind: "agent", id: found });
  await show();
  press(titled!);
  expect(shown()).toEqual({ kind: "agent", id: titled });
  expect(jumpTo).toHaveBeenCalledOnce();
});
