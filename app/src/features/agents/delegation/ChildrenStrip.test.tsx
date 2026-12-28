import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { AgentChildren, ChildState, RefusedWhy } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import * as tabs from "../../../workbench/open";
import { feedOf } from "../chat/feed";
import * as requested from "../chat/requested";
import { turn } from "../chat/test-composer";
import { mountTab } from "../chat/test-tab";
import { sizedList } from "../chat/testing";
import { StartWire } from "../start/start-wire";
import { chatTask, conversation, profiles } from "../test-fixtures";
import { ChildrenStrip } from "./ChildrenStrip";
import { child, group } from "./test-children";

const task = chatTask("p");
async function mount(data: AgentChildren, settings?: () => void) {
  const wire = new StartWire({});
  wire.answers["agents.profiles"] = () => ({ result: { items: profiles } });
  const feed = feedOf(wire.client, task.id);
  feed.accept(conversation("p", { delegates: true }));
  render(
    <RpcProvider client={wire.client}>
      <ChildrenStrip task={task} onSettings={settings}>
        {data}
      </ChildrenStrip>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  return { wire, feed };
}
const button = (name: string | RegExp) => screen.getByRole("button", { name });
function expand() {
  const summary = button(/^맡긴 작업 \d/);
  if (summary.getAttribute("aria-expanded") === "false") fireEvent.click(summary);
}
test.each<[ChildState, string, string[]]>([
  ["preparing", "준비하는 중", ["열기", "중단"]],
  ["running", "실행 중 · 3분", ["열기", "중단"]],
  ["waiting", "답을 기다립니다", ["요청 보기", "열기", "중단"]],
  ["stopping", "중단 확인 중", ["열기"]],
  ["unsure", "시작 확인 필요", ["열기"]],
  ["finished", "끝났습니다", ["결과를 지시에 넣기", "열기"]],
  ["failed", "실패했습니다", ["결과를 지시에 넣기", "열기"]],
  ["stopped", "중단했습니다", ["결과를 지시에 넣기", "열기"]],
  ["inTerminal", "터미널에서 이어 가는 중", ["열기"]],
  ["closed", "세션을 끝냈습니다", ["열기"]],
  ["deleted", "기록을 지웠습니다", []],
])("%s has the right words and buttons", async (state, words, buttons) => {
  await mount(
    group(
      child(state, 1, {
        request: state === "waiting" ? 42 : null,
        sinceMs: Date.now() - (state === "running" ? 180000 : 0),
        answer: "첫 줄\n다음 줄",
      }),
    ),
  );
  expand();
  expect(screen.getByText(words)).toBeInTheDocument();
  expect(
    screen
      .queryAllByRole("button")
      .map((b) => b.textContent)
      .filter((t) => !t?.startsWith("맡긴 작업") && t !== "모두 중단"),
  ).toEqual(buttons);
  if (state === "finished") expect(screen.getByText("첫 줄")).toBeInTheDocument();
});
test("uncertain usage does not hide the existing child's stop control or claim a total", async () => {
  const { wire } = await mount({ ...group(child("running")), budgetUncertain: true });
  const summary = button(/^맡긴 작업/);
  expect(summary).not.toHaveTextContent(/1\/3|실행 중 1/);
  expect(screen.getByRole("status")).toHaveTextContent("지금까지 맡긴 작업 수를 확인하지 못해");
  fireEvent.click(summary);
  fireEvent.click(button(/검토 중단/));
  await waitFor(() => expect(wire.request("agents.interrupt").params).toMatchObject({ id: "t1" }));
});

test("uncertain usage lets a parent with no visible children open settings and revoke", async () => {
  const settings = vi.fn();
  await mount({ ...group(), budgetUncertain: true }, settings);
  fireEvent.click(button("작업 위임 설정"));
  expect(settings).toHaveBeenCalledOnce();
});

test("repeated targets use their own titles and stop the selected task", async () => {
  const { wire } = await mount(
    group(child("running", 1, { title: "파일 A" }), child("running", 2, { name: "검토", title: "파일 B" })),
  );
  expand();
  expect(screen.getByRole("group", { name: "파일 A" })).toHaveTextContent("파일 A");
  expect(screen.getByRole("group", { name: "파일 B" })).toHaveTextContent("파일 B");
  fireEvent.click(button("파일 B 중단"));
  await waitFor(() => expect(wire.request("agents.interrupt").params).toMatchObject({ id: "t2" }));
});

test("a parked instruction points to the queue with no request or stop", async () => {
  await mount(group(child("paused")));
  expand();
  expect(screen.getByText(/예약 목록/)).toBeVisible();
  expect(screen.queryByRole("button", { name: /요청 보기|중단/ })).toBeNull();
  expect(button("열기")).toBeEnabled();
});

test("a refused follow-up identifies the child and what was not sent", async () => {
  await mount({
    ...group(child("finished", 1, { title: "파일 A" })),
    refused: { name: "검토", why: { kind: "permission" }, atMs: 1, child: 1 },
  });
  expect(screen.getByText(/파일 A.*지시를 보내지 않았습니다/)).toBeVisible();
});

test("a_seat_without_a_task_has_no_buttons", async () => {
  await mount(group(child("preparing", 1, { task: null, generation: null })));
  expand();
  expect(screen.getAllByRole("button")).toHaveLength(1);
  expect(screen.queryByText("/work")).toBeNull();
});
test("it_says_where_a_child_works", async () => {
  await mount(group(child(), child("running", 2, { location: "worktree", branch: "agent/test" })));
  expand();
  expect(screen.getByText("/work")).toBeInTheDocument();
  expect(screen.getByText("새 작업 폴더 · agent/test")).toBeInTheDocument();
});
test("a_child_in_the_terminal_cannot_be_stopped_here", async () => {
  await mount(group(child("inTerminal")));
  expand();
  expect(screen.queryByRole("button", { name: /중단/ })).toBeNull();
});
test("stop_all_stops_each_running_child", async () => {
  const { wire } = await mount(group(child(), child("waiting", 2), child("finished", 3), child("inTerminal", 4)));
  fireEvent.click(button("모두 중단"));
  await waitFor(() =>
    expect(wire.requests("agents.interrupt").map((r) => r.params)).toEqual(
      [1, 2].map((n) => ({ id: "t" + n, generation: n, what: { type: "everything" } })),
    ),
  );
});
test("a disabled grant offers no reconnect", async () => {
  await mount({ ...group(), enabled: false, link: "missing" });
  expect(screen.queryByRole("button", { name: "다시 열기" })).toBeNull();
});
test("a_missing_connection_is_told", async () => {
  const { feed } = await mount({ ...group(), link: "missing" });
  expect(
    screen.getByText("위임 도구가 연결되지 않았습니다. 이 대화의 도구가 작업을 맡기지 못합니다."),
  ).toBeInTheDocument();
  expect(button("다시 열기")).toBeInTheDocument();
  act(() => feed.accept(conversation("p", { turn, head: 2, delegates: true })));
  expect(screen.queryByRole("button", { name: "다시 열기" })).toBeNull();
});
test("a_refused_start_is_told", async () => {
  const reasons: [RefusedWhy, string][] = [
    [{ kind: "permission" }, "이 대화의 권한보다 넓습니다"],
    [{ kind: "shared", task: { id: "x", title: "정리", closed: false } }, "정리 작업이 같은 폴더에서 실행 중입니다"],
    [{ kind: "confirm", recheck: "profile" }, "도구 프로필이 바뀌었습니다"],
    [{ kind: "confirm", recheck: "folder" }, "폴더가 바뀌었습니다"],
    [{ kind: "confirm", recheck: "settings" }, "폴더의 도구 설정이 바뀌었습니다"],
    [{ kind: "confirm", recheck: "project" }, "프로젝트나 기준 브랜치를 쓸 수 없습니다"],
    [{ kind: "confirm", recheck: "permission" }, "이 권한을 지금은 쓸 수 없습니다"],
  ];
  const wire = new StartWire({});
  const settings = vi.fn();
  const view = render(<div />);
  for (const [why, text] of reasons) {
    view.rerender(
      <RpcProvider client={wire.client}>
        <ChildrenStrip task={task} onSettings={settings}>
          {{ ...group(), refused: { name: "검토", why, atMs: 1 } }}
        </ChildrenStrip>
      </RpcProvider>,
    );
    expect(screen.getByText("‘검토’를 시작하지 않았습니다: " + text)).toBeInTheDocument();
  }
  fireEvent.click(button("작업 위임 설정"));
  expect(settings).toHaveBeenCalledOnce();
});
test("a_waiting_child_opens_the_strip", async () => {
  await mount(group(child("waiting", 1, { request: 42 }), child("finished", 2)));
  expect(button("맡긴 작업 2/3 · 실행 중 1 · 답을 기다림 1")).toHaveAttribute("aria-expanded", "true");
  expect(button("요청 보기")).toBeInTheDocument();
});
test("the_card_is_answered_in_the_child_only", async () => {
  const open = vi.spyOn(tabs, "openTarget");
  const ask = vi.spyOn(requested, "askForRequest");
  await mount(group(child("waiting", 1, { request: 42 })));
  expect(screen.queryByRole("button", { name: /허용/ })).toBeNull();
  fireEvent.click(button("요청 보기"));
  expect(open).toHaveBeenCalledWith({ kind: "agent", id: "t1" }, { place: "preview" });
  expect(ask.mock.calls[0]?.[0]).toBe("t1");
  expect(open.mock.invocationCallOrder[0]!).toBeLessThan(ask.mock.invocationCallOrder[0]!);
});
test("an_unsure_start_has_no_retry", async () => {
  await mount(group(child("unsure")));
  expand();
  expect(
    screen.getByText("시작했는지 확인하지 못했습니다. 작업을 열어 지시가 들어갔는지 보세요. 다시 시작하지 않습니다."),
  ).toBeInTheDocument();
  expect(screen.queryByRole("button", { name: /다시/ })).toBeNull();
});

test("a dismissed answer can still be added from the strip", async () => {
  const { wire } = await mount(group(child("finished", 1, { answer: "첫 줄" })));
  wire.answers["agents.child_result"] = () => ({ result: { text: "전체 답", shortenedFrom: null } });
  wire.answers["secrets.mask"] = ({ text }) => ({ result: { text, count: 0 } });
  expand();
  fireEvent.click(button("결과를 지시에 넣기"));
  await waitFor(() => expect(button("결과를 지시에 넣기")).not.toHaveAttribute("aria-disabled"));
  expect(wire.request("agents.child_result").params).toEqual({ id: "p", number: 1 });
  expect(wire.requests("secrets.mask")).toHaveLength(1);
  expect(wire.requests("agents.news_taken")).toHaveLength(0);
  expect(wire.requests("agents.submit")).toHaveLength(0);
});

test("reviewed a direct stop refreshes even without a changed event", async () => {
  sizedList({ width: 800, height: 600, row: 100 });
  const wire = await mountTab({ delegates: true });
  await waitFor(() => expect(wire.requests("agents.children")).toHaveLength(1));
  await act(async () => wire.reply("agents.children", group(child())));
  await screen.findByRole("button", { name: /^맡긴 작업 1/ });
  expand();
  fireEvent.click(button("검토 중단"));
  await waitFor(() => expect(wire.requests("agents.interrupt")).toHaveLength(1));
  await act(async () => wire.reply("agents.interrupt", {}));
  await waitFor(() => expect(wire.requests("agents.children")).toHaveLength(2));
  await act(async () => wire.reply("agents.children", group(child("stopping", 1, { sinceMs: Date.now() }))));
  expect(await screen.findByText("중단 확인 중")).toBeInTheDocument();
});
test("reviewed each failed stop has a name", async () => {
  const { wire } = await mount(group(child(), child("running", 2)));
  wire.answers["agents.interrupt"] = () => ({ error: { code: "internal" } });
  fireEvent.click(button("모두 중단"));
  const alert = await screen.findByRole("alert");
  expect(alert).toHaveTextContent("검토");
  expect(alert).toHaveTextContent("시험");
});
