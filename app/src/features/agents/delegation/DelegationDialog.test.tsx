import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { Delegation, Recheck, SeenPair, SetDelegation } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { ChatHeader } from "../chat/ChatHeader";
import { feedOf } from "../chat/feed";
import { fakeClock } from "../chat/test-layout";
import { StartWire } from "../start/start-wire";
import { chatReady, chatTask, conversation, profiles } from "../test-fixtures";
import { DelegationDialog } from "./DelegationDialog";
import { recheckText } from "./delegationText";

const note = "폴더 안에서는 명령도 묻지 않고 실행합니다.";
const support = chatReady({
  support: [["delegation", "yes"]],
  permissions: [
    { value: "read-only", label: "읽기만", note: "읽습니다" },
    { value: "workspace", label: "폴더 안에서 쓰기", note },
    { value: "full", label: "모두 허용", note: "전부" },
  ],
  steps: [
    { value: "read-only", parent: "reads", child: "reads" },
    { value: "workspace", parent: "edits", child: "edits" },
    { value: "full", parent: "all", child: "all" },
  ],
});
const pair: SeenPair = {
  id: "t1",
  profile: "codex",
  name: "검토",
  place: { kind: "folder", path: "/other" },
  settings: { permission: "workspace" },
  shared: false,
  recheck: null,
  others: [],
  label: "폴더 안에서 쓰기",
  note,
  step: "edits",
  cap: "edits",
};
const fresh: Delegation = {
  enabled: false,
  version: 2,
  used: 0,
  limit: 3,
  runningLimit: 2,
  link: "off",
  step: "edits",
  pairs: [],
  refused: null,
};
const button = (name: string) => screen.getByRole("button", { name });
const click = (name: string) => fireEvent.click(button(name));
const toggle = () => screen.getByRole("checkbox", { name: "작업 위임 켜기" });
async function open(over: Partial<Delegation> = {}, others: string[] = []) {
  const wire = new StartWire({});
  wire.capabilities = support;
  wire.answers["agents.profiles"] = () => ({ result: { items: profiles } });
  wire.answers["agents.delegation"] = () => ({ result: { ...fresh, ...over } });
  wire.answers["agents.folder_workers"] = () => ({
    result: others.map((title, i) => ({ title, id: String(i), closed: false })),
  });
  const onClose = vi.fn();
  const task = { ...chatTask("p"), profile: "codex", projectId: null };
  render(
    <RpcProvider client={wire.client}>
      <DelegationDialog of={{ task, chat: conversation("p", { tool: "codex" }) }} onClose={onClose} />
    </RpcProvider>,
  );
  await screen.findByRole("checkbox", { name: "작업 위임 켜기" });
  const saves = () => wire.requests("agents.set_delegation").map((r) => r.params as SetDelegation);
  const save = async () => {
    click("저장");
    await waitFor(() => expect(saves()).toHaveLength(1));
    return saves()[0]!;
  };
  return { wire, onClose, save, saves };
}
test("it_starts_switched_off_and_says_what_it_does", async () => {
  await open();
  expect(toggle()).not.toBeChecked();
  const dialog = screen.getByRole("dialog", { name: "작업 위임" });
  for (const line of [
    "켜면 Codex가 아래 대상에 스스로 작업을 맡깁니다. 지시와 결과가 도구 사이를 오가고, 맡은 도구의 구독 사용량이나 비용이 들며, 파일이 바뀔 수 있습니다.",
    "이 대화에서 모두 3번, 함께 2개까지 맡깁니다. 맡은 작업은 다시 맡기지 못합니다.",
    "폴더는 시작하는 곳입니다. 그 밖의 파일을 막지는 않습니다. 도구가 스스로 만드는 내부 작업은 세지 않습니다.",
    "권한은 도구마다 뜻이 다릅니다. 도구 설정에서 이미 허용해 둔 일은 묻지 않고 실행할 수 있습니다.",
  ])
    expect(dialog).toHaveTextContent(line);
  fireEvent.click(toggle());
  expect(button("저장")).toBeDisabled();
  expect(dialog).toHaveTextContent("켜려면 도구를 다시 엽니다. 대화는 이어집니다.");
});
test("each_target_shows_the_tools_own_words", async () => {
  await open({ pairs: [pair] });
  const row = screen.getByRole("listitem");
  expect(row).toHaveTextContent("작업 폴더 안에서는 묻지 않고 고칩니다");
  expect(row).toHaveTextContent(note);
  expect(row).toHaveTextContent("폴더 안에서 쓰기");
});
async function add() {
  await open();
  fireEvent.click(toggle());
  click("대상 추가");
  await userEvent.click(await screen.findByRole("button", { name: /^권한 / }));
  await screen.findByRole("menuitemradio", { name: "읽기만" });
}
test("a_target_needs_a_chosen_permission", async () => {
  await add();
  expect(screen.queryByRole("menuitemradio", { name: "도구 설정대로" })).toBeNull();
  expect(screen.getByRole("menuitemradio", { name: "모두 허용" })).toHaveAttribute("aria-disabled", "true");
  await userEvent.keyboard("{Escape}");
  expect(button("확인")).toBeDisabled();
});
test("the_parents_own_folder_needs_a_tick", async () => {
  await add();
  await userEvent.click(screen.getByRole("menuitemradio", { name: "폴더 안에서 쓰기" }));
  expect(screen.getByText("이 대화도 이 폴더에서 작업합니다.")).toBeVisible();
  expect(button("확인")).toBeDisabled();
  fireEvent.click(screen.getByRole("checkbox", { name: "이 폴더에서 다른 작업이 함께 파일을 바꿀 수 있습니다" }));
  expect(button("확인")).toBeEnabled();
});
test("a_folder_with_others_names_them_and_does_not_block", async () => {
  const { wire } = await open({ enabled: true, pairs: [pair] }, ["검사", "작성", "시험", "정리"]);
  click("고치기");
  await screen.findByText(
    "검사 외 3개 작업도 이 폴더를 씁니다. 체크하지 않으면 그 작업이 실행 중일 때는 시작하지 않습니다.",
  );
  expect(wire.request("agents.folder_workers").params).toEqual({ id: "p", path: "/other" });
  expect(button("확인")).toBeEnabled();
});
const reasons: Recheck[] = ["profile", "folder", "settings", "project", "permission"];
test.each(reasons)("a_changed_target_is_asked_again (%s)", async (recheck) => {
  const { save, saves } = await open({ enabled: true, pairs: [{ ...pair, recheck }] });
  expect(screen.getByText(recheckText(recheck))).toBeVisible();
  click("다시 확인");
  expect(screen.getByLabelText("이름")).toHaveValue("검토");
  expect(saves()).toHaveLength(0);
  await waitFor(() => expect(button("확인")).toBeEnabled());
  click("확인");
  expect((await save()).pairs[0]).toMatchObject({ confirm: true, id: "t1" });
});
test("a_rename_alone_is_not_a_confirmation", async () => {
  const { save } = await open({ enabled: true, pairs: [{ ...pair, recheck: "settings" }] });
  click("고치기");
  fireEvent.change(screen.getByLabelText("이름"), { target: { value: "다른 이름" } });
  await waitFor(() => expect(button("확인")).toBeEnabled());
  click("확인");
  expect((await save()).pairs[0]).toEqual({
    confirm: false,
    id: "t1",
    name: "다른 이름",
    profile: "codex",
    place: pair.place,
    settings: pair.settings,
    shared: false,
  });
});
test("an_unconfirmed_target_can_stay", async () => {
  const { save } = await open({ pairs: [{ ...pair, recheck: "folder" }] });
  fireEvent.click(toggle());
  expect((await save()).pairs[0]?.confirm).toBe(false);
});
const trust = (digest: string) => ({
  error: {
    code: "agents.folder_trust",
    detail: { digest, folder: "/" + digest, files: ["settings"], more: 0, without: true, note: null },
  },
});
test("two_folder_questions_follow_each_other", async () => {
  const { later } = fakeClock();
  const { wire, saves, onClose } = await open({
    pairs: [pair, { ...pair, id: "t2", name: "시험", place: { kind: "folder", path: "/second" } }],
  });
  let round = 0;
  wire.answers["agents.set_delegation"] = () =>
    ++round === 3 ? { result: { ...fresh, enabled: true } } : trust(String(round));
  fireEvent.click(toggle());
  click("저장");
  for (const digest of ["1", "2"]) {
    await screen.findByText("/" + digest);
    await later();
    fireEvent.click(button("이 폴더의 설정을 쓰고 저장"));
  }
  await waitFor(() => expect(onClose).toHaveBeenCalledOnce());
  expect(saves().map((p) => p.trust?.digest)).toEqual([undefined, "1", "2"]);
});
test("another_window_was_first", async () => {
  const { wire, saves } = await open({ pairs: [pair] });
  wire.answers["agents.set_delegation"] = () => ({
    error: { code: "agents.delegation_changed", detail: { version: 3 } },
  });
  wire.answers["agents.delegation"] = () => ({
    result: { ...fresh, version: 3, pairs: [{ ...pair, name: "다른 값" }] },
  });
  fireEvent.click(toggle());
  click("저장");
  await screen.findByText("다른 값");
  expect(screen.getAllByText("다른 창에서 바뀜").length).toBeGreaterThan(0);
  expect(screen.getByText("검토")).toBeVisible();
  expect(saves().map((s) => s.version)).toEqual([2]);
  expect(button("저장")).toBeDisabled();
  click("바뀐 설정 확인");
  wire.answers["agents.set_delegation"] = () => ({ result: { ...fresh, version: 4, enabled: true } });
  click("저장");
  await waitFor(() => expect(saves().map((s) => s.version)).toEqual([2, 3]));
});
test("a_refused_folder_keeps_what_was_typed", async () => {
  const { wire, onClose } = await open({ pairs: [pair] });
  wire.answers["agents.set_delegation"] = () => trust("one");
  fireEvent.click(toggle());
  click("고치기");
  fireEvent.change(screen.getByLabelText("이름"), { target: { value: "작성 중" } });
  await waitFor(() => expect(button("확인")).toBeEnabled());
  click("확인");
  click("저장");
  const asked = await screen.findByRole("dialog", { name: "이 폴더의 도구 설정을 쓸까요?" });
  fireEvent.click(within(asked).getByRole("button", { name: "취소" }));
  expect(await screen.findByText("작성 중")).toBeVisible();
  expect(onClose).not.toHaveBeenCalled();
});
test("a refused pair is identified in its row and leaving asks first", async () => {
  const { wire, onClose } = await open({ pairs: [pair] });
  wire.answers["agents.set_delegation"] = () => ({
    error: { code: "agents.pair_invalid", detail: { name: "검토", why: "wider" } },
  });
  fireEvent.click(toggle());
  click("저장");
  expect(await within(screen.getByRole("listitem")).findByRole("alert")).toHaveTextContent(
    "이 대화보다 넓은 권한입니다",
  );
  click("취소");
  expect(onClose).not.toHaveBeenCalled();
  click("버리기");
  expect(onClose).toHaveBeenCalledOnce();
});

test("the header uses enabled, restores focus and omits the button for children", async () => {
  const wire = new StartWire({});
  wire.capabilities = support;
  wire.answers["agents.profiles"] = () => ({ result: { items: profiles } });
  wire.answers["agents.delegation"] = () => ({ result: { ...fresh, step: null } });
  const task = chatTask("header");
  const feed = feedOf(wire.client, task.id);
  const chat = conversation(task.id, { delegates: true });
  feed.accept(chat);
  render(
    <RpcProvider client={wire.client}>
      <ChatHeader task={task} feed={feed} />
    </RpcProvider>,
  );
  const trigger = await screen.findByRole("button", { name: "작업 위임: 꺼짐" });
  await userEvent.click(trigger);
  await screen.findByText("작업 위임을 켜려면 이 대화의 권한을 먼저 선택하세요.");
  expect(button("저장")).toBeDisabled();
  await userEvent.keyboard("{Escape}");
  await waitFor(() => expect(trigger).toHaveFocus());
  act(() => feed.accept({ ...chat, delegatedBy: { id: "parent", closed: false, title: "부모" } }));
  expect(trigger).not.toBeInTheDocument();
});

test("targets can be prepared before switching on, and saving off explains what will be dropped", async () => {
  const { save } = await open();
  click("대상 추가");
  await userEvent.click(await screen.findByRole("button", { name: /^권한 / }));
  await userEvent.click(await screen.findByRole("menuitemradio", { name: "읽기만" }));
  click("확인");
  expect(toggle()).not.toBeChecked();
  expect(screen.getByRole("status")).toHaveTextContent("꺼진 채로 저장하면");
  fireEvent.click(toggle());
  expect((await save()).pairs[0]).toMatchObject({ confirm: true, settings: { permission: "read-only" } });
});
test("the daemon supplies the budget of a continued conversation", async () => {
  const wire = new StartWire({});
  wire.answers["agents.delegation"] = () => ({ result: { ...fresh, limit: 6, runningLimit: 4, used: 2 } });
  wire.answers["agents.profiles"] = () => ({ result: { items: profiles } });
  render(
    <RpcProvider client={wire.client}>
      <DelegationDialog
        of={{ task: { ...chatTask("after"), continues: "before" }, chat: conversation("after") }}
        onClose={vi.fn()}
      />
    </RpcProvider>,
  );
  expect(await screen.findByText("앞 대화에서 2번 썼습니다. 4번 남았습니다.")).toBeVisible();
  expect(screen.getByText(/모두 6번, 함께 4개까지/)).toBeVisible();
});

test("a rename keeps prior sharing when a changed profile now reports a read-only step", async () => {
  const original: SeenPair = { ...pair, recheck: "profile", shared: true, settings: { permission: "read-only" } };
  const { save } = await open({ enabled: true, pairs: [original] });
  click("고치기");
  fireEvent.change(screen.getByLabelText("이름"), { target: { value: "검토 2" } });
  await waitFor(() => expect(button("확인")).toBeEnabled());
  click("확인");
  expect((await save()).pairs[0]).toMatchObject({ confirm: false, shared: true, name: "검토 2" });
});
