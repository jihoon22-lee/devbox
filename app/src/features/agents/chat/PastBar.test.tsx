import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { PastTask } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { activePane } from "../../../workbench/layout";
import { resetWorkbench, useWorkbench } from "../../../workbench/store";
import { ProjectWire } from "../../projects/test-wire";
import { chatTask } from "../test-fixtures";
import { PastBar } from "./PastBar";

const main = vi.hoisted(() => ({ asked: [] as unknown[] }));
vi.mock("../../../shell/openMain", () => ({ openMain: (request: unknown) => main.asked.push(request) }));

beforeEach(() => {
  resetWorkbench();
  main.asked = [];
  vi.stubEnv("TZ", "Asia/Seoul");
});
afterEach(() => {
  cleanup();
  vi.unstubAllEnvs();
  window.name = "";
});

const linked = (over: Partial<PastTask> = {}): PastTask => ({
  carryOn: { state: "ready", alone: false },
  before: null,
  after: [],
  leaves: {} as never,
  ...over,
});
async function mount(over: Partial<ReturnType<typeof chatTask>> = {}) {
  const closedMs = new Date(new Date().getFullYear(), 11, 23, 14, 20).getTime();
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <PastBar task={{ ...chatTask("c", "closed"), closedMs, ...over }} />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.past")).toHaveLength(1));
  return wire;
}
const bar = () => screen.getByRole("group", { name: "지난 대화" });
const MENU = "더 보기";
const names = () =>
  within(bar())
    .getAllByRole("button")
    .map((button) => button.textContent?.trim());
const shown = () => activePane(useWorkbench.getState().layout);

test("says when it ended, before anything is read", async () => {
  const wire = await mount();
  expect(wire.request("agents.past").params).toEqual({ id: "c" });
  expect(bar()).toHaveTextContent("12월 23일 14:20에 끝낸 대화입니다. 읽기만 할 수 있습니다.");
  expect(names()).toEqual([MENU]);
  await act(async () => wire.reply("agents.past", linked()));
  await waitFor(() => expect(names()).toEqual(["이어서 하기", "다른 도구로 인계", MENU]));
});

test("a held conversation has only its holder and no handover", async () => {
  const wire = await mount();
  await act(async () =>
    wire.reply(
      "agents.past",
      linked({ carryOn: { state: "held", task: { id: "other", closed: false, title: "다른 작업" } } }),
    ),
  );
  await screen.findByText("그 작업으로 가기");
  expect(names()).toEqual(["그 작업으로 가기", MENU]);
});
test("the tasks before and after it are named and gone to", async () => {
  const wire = await mount();
  await act(async () =>
    wire.reply(
      "agents.past",
      linked({
        before: { id: "b", title: "먼저\n한 일\u202e", closed: true },
        after: [
          { id: "e", title: "<b>둘째</b>", closed: false },
          { id: "d", title: "첫째", closed: true },
        ],
      }),
    ),
  );
  await waitFor(() =>
    expect(names()).toEqual([
      "이어서 한 작업: <b>둘째</b>",
      "이어서 한 작업: 첫째",
      "앞의 작업: 먼저 한 일\\u{202e}",
      "이어서 하기",
      "다른 도구로 인계",
      MENU,
    ]),
  );
  fireEvent.click(within(bar()).getByRole("button", { name: "이어서 한 작업: 첫째" }));
  expect(shown()).toEqual({ kind: "agent", id: "d" });
  expect(useWorkbench.getState().layout.tabs.at(-1)!.preview).toBe(true);
  expect(main.asked).toEqual([]);
  // A popout has no tabs: the main window opens it.
  window.name = "popout-agent-c";
  fireEvent.click(within(bar()).getByRole("button", { name: /^앞의 작업/ }));
  expect(main.asked).toEqual([{ agent: "b" }]);
});

test("links that were not read say so, and are asked for again", async () => {
  const wire = await mount();
  await act(async () => wire.fail("agents.past"));
  expect(await within(bar()).findByRole("alert")).toHaveTextContent("예상하지 못한 문제가 생겼습니다.");
  fireEvent.click(within(bar()).getByRole("button", { name: "다시 시도" }));
  await waitFor(() => expect(wire.requests("agents.past")).toHaveLength(2));
  await act(async () => wire.reply("agents.past", linked({ before: { id: "b", title: "앞", closed: true } })));
  expect(await within(bar()).findByRole("button", { name: "앞의 작업: 앞" })).toBeInTheDocument();
  expect(within(bar()).queryByRole("alert")).toBeNull();
});
