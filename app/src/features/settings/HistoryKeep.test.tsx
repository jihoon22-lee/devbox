import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { HistoryKeep as Keep } from "../../rpc/gen/rpc";
import { RpcProvider } from "../../rpc/RpcProvider";
import { ProjectWire } from "../projects/test-wire";
import { HistoryKeep } from "./HistoryKeep";

afterEach(cleanup);

const GET = "agents.history_keep";
const SET = "agents.history_keep_set";
const keep = (days: number | null, count = 0, skipped = 0): Keep => ({ days, count, skipped });

async function mount(stored: number | null) {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <HistoryKeep />
    </RpcProvider>,
  );
  const asked = (count: number, method = GET) => waitFor(() => expect(wire.requests(method)).toHaveLength(count));
  const reply = (method: string, result: Keep) => act(async () => wire.reply(method, result));
  await asked(1);
  expect(section().getByRole("status")).toHaveTextContent("보관 기간을 불러오고 지울 기록을 세는 중…");
  await reply(GET, keep(stored, 7));
  await screen.findByRole("combobox");
  return { wire, asked, reply };
}
// Also behind the question.
const section = () => within(screen.getByRole("region", { name: "지난 대화 보관", hidden: true }));
const choice = () => section().getByRole<HTMLSelectElement>("combobox", { name: "지난 대화 보관", hidden: true });
const shown = () => choice().selectedOptions[0]!.textContent;
const choose = (name: string) =>
  act(async () => {
    const option = within(choice()).getByRole<HTMLOptionElement>("option", { name });
    fireEvent.change(choice(), { target: { value: option.value } });
  });
const dialog = () => within(screen.getByRole("dialog"));
const confirm = () => dialog().getByRole("button", { name: /^(보관 기간 바꾸기|바꾸는 중…)$/ });

test("a_shorter_time_shows_the_number_first", async () => {
  const { wire, asked, reply } = await mount(null);
  expect(shown()).toBe("직접 지울 때까지");
  expect([...choice().options].map((option) => option.textContent)).toEqual([
    "직접 지울 때까지",
    "30일",
    "90일",
    "180일",
  ]);
  expect(section().getByText(/작업 폴더나 브랜치가 남은 기록은 정리된 뒤에 지웁니다\./)).toBeInTheDocument();
  expect(section().getByText(/이 PC의 Devbox에만 적용됩니다\./)).toBeInTheDocument();
  await choose("30일");
  // Asked at once: a question that comes with the number would come in the middle of something else.
  expect(dialog().getByRole("button", { name: "취소" })).toHaveFocus();
  expect(dialog().getByRole("status")).toHaveTextContent("지울 기록을 세는 중…");
  expect(confirm()).toHaveAttribute("aria-disabled", "true");
  expect(confirm()).toHaveAccessibleDescription("지울 기록을 세는 중…");
  fireEvent.click(confirm());
  await asked(2);
  expect(wire.request(GET, -1).params).toEqual({ days: 30 });
  await reply(GET, keep(null, 12, 3));
  expect(
    await dialog().findByText(
      "끝난 지 30일이 지난 기록 12개를 지우고, 앞으로 매일 확인해 지웁니다. 되돌릴 수 없습니다.",
    ),
  ).toBeInTheDocument();
  expect(
    dialog().getByText(
      "작업 폴더나 브랜치가 남은 3개는 지금 지우지 않습니다. 폴더와 브랜치가 정리되면 그 기록도 지웁니다.",
    ),
  ).toBeInTheDocument();
  expect(dialog().getByText("앞서 만든 Devbox 백업에는 이 기록이 그대로 있습니다.")).toBeInTheDocument();
  expect(shown()).toBe("직접 지울 때까지");
  expect(wire.requests(SET)).toHaveLength(0);
  fireEvent.click(confirm());
  fireEvent.click(confirm());
  await asked(1, SET);
  expect(wire.request(SET)).toMatchObject({
    params: { days: 30, expect: null, count: 12 },
    clientRequestId: expect.any(String),
  });
  await reply(SET, keep(30, 12, 3));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(shown()).toBe("30일");
  expect(wire.requests(SET)).toHaveLength(1);
});

test("a question that is cancelled changes nothing", async () => {
  const { wire, asked, reply } = await mount(180);
  await choose("90일");
  await asked(2);
  await reply(GET, keep(180, 1));
  await dialog().findByText(/기록 1개를 지우고/);
  // Nothing stays of what is not there.
  expect(dialog().queryByText(/작업 폴더나 브랜치가 남은/)).toBeNull();
  fireEvent.click(dialog().getByRole("button", { name: "취소" }));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(shown()).toBe("180일");
  expect(wire.requests(SET)).toHaveLength(0);
  // Asked again it is counted again: the number of before is not shown.
  await choose("90일");
  await asked(3);
  expect(dialog().queryByText(/기록 1개를/)).toBeNull();
  expect(confirm()).toHaveAttribute("aria-disabled", "true");
});

test("without the number the time cannot be changed", async () => {
  const { wire, asked, reply } = await mount(null);
  await choose("30일");
  await asked(2);
  await act(async () => wire.fail(GET));
  expect(await dialog().findByRole("alert")).toHaveTextContent("예상하지 못한 문제가 생겼습니다.");
  expect(confirm()).toHaveAttribute("aria-disabled", "true");
  expect(confirm()).toHaveAccessibleDescription("지울 기록을 세지 못해 바꿀 수 없습니다.");
  fireEvent.click(confirm());
  expect(wire.requests(SET)).toHaveLength(0);
  fireEvent.click(dialog().getByRole("button", { name: "다시 시도" }));
  await asked(3);
  await reply(GET, keep(null, 2));
  await waitFor(() => expect(confirm()).not.toHaveAttribute("aria-disabled"));
  expect(dialog().queryByRole("alert")).toBeNull();
});

test("a_longer_time_asks_nothing", async () => {
  const { wire, asked, reply } = await mount(30);
  expect(shown()).toBe("30일");
  await choose("90일");
  expect(screen.queryByRole("dialog")).toBeNull();
  // Read once more: another window may have chosen a longer one, and this would delete then.
  await asked(2);
  expect(wire.request(GET, -1).params).toEqual({});
  expect(wire.requests(SET)).toHaveLength(0);
  expect(section().getByRole("status")).toHaveTextContent("보관 기간을 바꾸는 중…");
  await reply(GET, keep(30, 7));
  await asked(1, SET);
  expect(wire.request(SET).params).toEqual({ days: 90, expect: 30 });
  // Pressed while it is on its way: not another one.
  await choose("180일");
  await reply(SET, keep(90, 1));
  await waitFor(() => expect(shown()).toBe("90일"));
  await choose("직접 지울 때까지");
  await asked(2, SET);
  expect(wire.request(SET, -1).params).toEqual({ days: null, expect: 90 });
  await reply(SET, keep(null));
  await waitFor(() => expect(shown()).toBe("직접 지울 때까지"));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(wire.requests(SET)).toHaveLength(2);
});

test("a time that is not longer any more is not taken without a question", async () => {
  const { wire, asked, reply } = await mount(30);
  await choose("90일");
  await asked(2);
  await reply(GET, keep(null));
  expect(await section().findByText(/다른 창에서 보관 기간을 바꿨습니다\./)).toBeInTheDocument();
  expect(shown()).toBe("직접 지울 때까지");
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(wire.requests(SET)).toHaveLength(0);
});

test("a change after the last read rejects an apparent extension", async () => {
  const { wire, asked, reply } = await mount(30);
  await choose("90일");
  await asked(2);
  await reply(GET, keep(30));
  await asked(1, SET);
  await act(async () =>
    wire.deliver({ type: "response", id: wire.request(SET).id, error: { code: "agents.state_changed" } }),
  );
  await asked(3);
  await reply(GET, keep(null));
  await waitFor(() => expect(shown()).toBe("직접 지울 때까지"));
  expect(await section().findByText(/다른 창에서 보관 기간을 바꿨습니다/)).toBeInTheDocument();
  expect(wire.requests(SET)).toHaveLength(1);
});

test("a higher count asks again with the new numbers", async () => {
  const { wire, asked, reply } = await mount(180);
  await choose("30일");
  await asked(2);
  await reply(GET, keep(180, 2, 2));
  await dialog().findByText(/기록 2개를 지우고/);
  fireEvent.click(confirm());
  await asked(1, SET);
  await reply(SET, keep(180, 3, 1));
  expect(await dialog().findByText(/기록 3개를 지우고/)).toBeInTheDocument();
  expect(
    dialog().getByText(/브랜치가 남은 1개는 지금 지우지 않습니다\. 폴더와 브랜치가 정리되면 그 기록도 지웁니다\./),
  ).toBeInTheDocument();
  expect(shown()).toBe("180일");
  expect(wire.requests(SET)).toHaveLength(1);
  fireEvent.click(confirm());
  await asked(2, SET);
  expect(wire.request(SET, -1).params).toEqual({ days: 30, expect: 180, count: 3 });
  await reply(SET, keep(30, 3, 1));
  await waitFor(() => expect(shown()).toBe("30일"));
});

test("the choice of another window that was faster is shown", async () => {
  const { asked, reply } = await mount(null);
  await choose("30일");
  await asked(2);
  await reply(GET, keep(null, 2));
  await waitFor(() => expect(confirm()).not.toHaveAttribute("aria-disabled"));
  fireEvent.click(confirm());
  await asked(1, SET);
  await reply(SET, keep(180, 0));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(shown()).toBe("180일");
  expect(section().getByText(/다른 창에서 보관 기간을 바꿨습니다\./)).toBeInTheDocument();
});

test("after a failure the choice is read again", async () => {
  const { wire, asked, reply } = await mount(30);
  // Stored, but not counted: the longer time holds.
  await choose("180일");
  await asked(2);
  await reply(GET, keep(30));
  await asked(1, SET);
  await act(async () => wire.fail(SET));
  await asked(3);
  await reply(GET, keep(180));
  await waitFor(() => expect(shown()).toBe("180일"));
  expect(section().queryByRole("alert")).toBeNull();
  // Not stored.
  await choose("90일");
  await asked(4);
  await reply(GET, keep(180, 1));
  await waitFor(() => expect(confirm()).not.toHaveAttribute("aria-disabled"));
  fireEvent.click(confirm());
  await asked(2, SET);
  await act(async () => wire.fail(SET));
  await asked(5);
  expect(wire.request(GET, -1).params).toEqual({});
  await reply(GET, keep(180));
  // Said where it happened, and the same button tries again.
  expect(await dialog().findByRole("alert")).toHaveTextContent("예상하지 못한 문제가 생겼습니다.");
  await waitFor(() => expect(confirm()).not.toHaveAttribute("aria-disabled"));
  fireEvent.click(confirm());
  await asked(3, SET);
  await reply(SET, keep(90, 1));
  await waitFor(() => expect(shown()).toBe("90일"));
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("a choice that was not read says so, with a way to try again", async () => {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <HistoryKeep />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests(GET)).toHaveLength(1));
  await act(async () => wire.fail(GET));
  expect(await section().findByRole("alert")).toHaveTextContent("보관 기간을 불러오지 못했습니다.");
  expect(section().queryByRole("combobox")).toBeNull();
  fireEvent.click(section().getByRole("button", { name: "다시 시도" }));
  await waitFor(() => expect(wire.requests(GET)).toHaveLength(2));
  await act(async () => wire.reply(GET, keep(90)));
  await waitFor(() => expect(shown()).toBe("90일"));
  expect(section().queryByRole("alert")).toBeNull();
});
