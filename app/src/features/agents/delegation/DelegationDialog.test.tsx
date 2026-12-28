import { useQueryClient } from "@tanstack/react-query";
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
  expect(row).toHaveTextContent("위임할 때 비교하는 권한: 폴더 안 수정");
  expect(row).toHaveTextContent(note);
  expect(row).toHaveTextContent("폴더 안에서 쓰기");
});
test.each(["명령 실행을 먼저 묻습니다.", "명령은 먼저 묻습니다.", "모든 일을 묻지 않고 합니다."])(
  "full access keeps the mode note %s",
  async (note) => {
    await open({ step: "all", pairs: [{ ...pair, step: "all", note }] });
    const row = screen.getByRole("listitem");
    expect(row).toHaveTextContent(note);
    expect(row).toHaveTextContent("위임할 때 비교하는 권한: 모두 허용");
    expect(row).not.toHaveTextContent("묻지 않고 모두 실행합니다");
  },
);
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
  click("고치기 검토");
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
  click("다시 확인 검토");
  expect(screen.getByLabelText("이름")).toHaveValue("검토");
  expect(saves()).toHaveLength(0);
  await waitFor(() => expect(button("확인")).toBeEnabled());
  click("확인");
  expect((await save()).pairs[0]).toMatchObject({ confirm: true, id: "t1" });
});
test("a_rename_alone_is_not_a_confirmation", async () => {
  const { save } = await open({ enabled: true, pairs: [{ ...pair, recheck: "settings" }] });
  click("고치기 검토");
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
  expect(screen.getByText("다른 값")).toBeVisible();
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
  click("고치기 검토");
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

test.each(["step", "probe", "profiles"])("an enabled grant can be revoked without %s", async (missing) => {
  const wire = new StartWire({});
  wire.capabilities = missing === "probe" ? null : support;
  if (missing === "probe") wire.answers["agents.capabilities"] = () => ({ error: { code: "internal" } });
  if (missing !== "profiles") wire.answers["agents.profiles"] = () => ({ result: { items: profiles } });
  wire.answers["agents.delegation"] = () => ({
    result: {
      ...fresh,
      enabled: true,
      step: missing === "step" ? null : "edits",
      pairs: [{ ...pair, recheck: "profile" }],
    },
  });
  wire.answers["agents.set_delegation"] = () => ({ result: { ...fresh, version: 3 } });
  const task = chatTask("revoke");
  const feed = feedOf(wire.client, task.id);
  feed.accept(conversation(task.id, { delegates: true, generation: 7 }));
  render(
    <RpcProvider client={wire.client}>
      <ChatHeader task={task} feed={feed} />
    </RpcProvider>,
  );
  fireEvent.click(await screen.findByRole("button", { name: "작업 위임: 켜짐" }));
  fireEvent.click(await screen.findByRole("button", { name: "작업 위임 끄기" }));
  await waitFor(() => expect(wire.requests("agents.set_delegation")).toHaveLength(1));
  expect(wire.request("agents.set_delegation").params).toMatchObject({
    id: task.id,
    generation: 7,
    version: 2,
    enabled: false,
    pairs: [],
  });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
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
test.each(["before", undefined])("the budget still shows after a predecessor is removed (%s)", async (continues) => {
  const wire = new StartWire({});
  wire.answers["agents.delegation"] = () => ({ result: { ...fresh, limit: 6, runningLimit: 4, used: 2 } });
  wire.answers["agents.profiles"] = () => ({ result: { items: profiles } });
  render(
    <RpcProvider client={wire.client}>
      <DelegationDialog
        of={{ task: { ...chatTask("after"), continues }, chat: conversation("after") }}
        onClose={vi.fn()}
      />
    </RpcProvider>,
  );
  expect(await screen.findByText("지금까지 2번 썼습니다. 4번 남았습니다.")).toBeVisible();
  expect(screen.getByText(/모두 6번, 함께 4개까지/)).toBeVisible();
});

test("a rename keeps prior sharing when a changed profile now reports a read-only step", async () => {
  const original: SeenPair = { ...pair, recheck: "profile", shared: true, settings: { permission: "read-only" } };
  const { save } = await open({ enabled: true, pairs: [original] });
  click("고치기 검토");
  fireEvent.change(screen.getByLabelText("이름"), { target: { value: "검토 2" } });
  await waitFor(() => expect(button("확인")).toBeEnabled());
  click("확인");
  expect((await save()).pairs[0]).toMatchObject({ confirm: false, shared: true, name: "검토 2" });
});

async function rename() {
  click("고치기 검토");
  fireEvent.change(screen.getByLabelText("이름"), { target: { value: "내 변경" } });
  await waitFor(() => expect(button("확인")).toBeEnabled());
  click("확인");
}
function compete(wire: StartWire, pairs: SeenPair[]) {
  wire.answers["agents.set_delegation"] = () => ({
    error: { code: "agents.delegation_changed", detail: { version: 3 } },
  });
  wire.answers["agents.delegation"] = () => ({ result: { ...fresh, enabled: true, version: 3, pairs } });
  click("저장");
}
test("a conflict merges disjoint edits, additions and removals", async () => {
  const { wire, saves } = await open({
    enabled: true,
    pairs: [pair, { ...pair, id: "t2", name: "옛 이름" }, { ...pair, id: "t3", name: "없어질 대상" }],
  });
  await rename();
  compete(wire, [pair, { ...pair, id: "t2", name: "다른 변경" }, { ...pair, id: "t4", name: "새 대상" }]);
  await screen.findByText("바뀐 설정 확인");
  click("바뀐 설정 확인");
  click("저장");
  await waitFor(() => expect(saves()).toHaveLength(2));
  expect(saves()[1]?.pairs.map((p) => [p.id, p.name, p.confirm])).toEqual([
    ["t1", "내 변경", false],
    ["t2", "다른 변경", false],
    ["t4", "새 대상", false],
  ]);
});
test("restoring a concurrently deleted target needs a new confirmation and no id", async () => {
  const { wire, saves } = await open({ enabled: true, pairs: [pair] });
  await rename();
  compete(wire, []);
  await screen.findByText("내 변경 유지");
  expect(button("저장")).toBeDisabled();
  click("내 변경 유지");
  click("바뀐 설정 확인");
  expect(button("저장")).toBeDisabled();
  click("다시 확인 내 변경");
  await waitFor(() => expect(button("확인")).toBeEnabled());
  click("확인");
  click("저장");
  await waitFor(() => expect(saves()).toHaveLength(2));
  const sent = saves()[1]!.pairs[0]!;
  expect(sent).not.toHaveProperty("id");
  expect(sent).toMatchObject({ name: "내 변경", confirm: true, step: "edits" });
});
test("a reopened conversation refreshes its generation after review without losing the edit", async () => {
  const { wire, saves } = await open({ enabled: true, pairs: [pair] });
  await rename();
  wire.answers["agents.conversation"] = () => ({ result: conversation("p", { generation: 7 }) });
  wire.answers["agents.set_delegation"] = () => ({ error: { code: "agents.chat_changed", detail: { generation: 7 } } });
  click("저장");
  await screen.findByText(/그 사이 대화가 다시 열렸습니다/);
  expect(button("저장")).toBeDisabled();
  click("바뀐 설정 확인");
  wire.answers["agents.set_delegation"] = () => ({ result: fresh });
  click("저장");
  await waitFor(() => expect(saves()).toHaveLength(2));
  expect(saves()[1]).toMatchObject({ generation: 7, pairs: [{ name: "내 변경" }] });
});
test("the selected path keeps trailing spaces and the server explains a shared alias", async () => {
  const { wire, saves } = await open({ enabled: true, pairs: [pair] });
  click("고치기 검토");
  click("다른 폴더…");
  fireEvent.change(screen.getByLabelText("폴더"), { target: { value: "/alias " } });
  click("선택");
  await waitFor(() => expect(wire.requests("agents.folder_workers").at(-1)?.params).toMatchObject({ path: "/alias " }));
  await waitFor(() => expect(button("확인")).toBeEnabled());
  click("확인");
  wire.answers["agents.set_delegation"] = () => ({
    error: { code: "agents.pair_invalid", detail: { name: "검토", why: "shared", folder: "/fixture/worktree" } },
  });
  click("저장");
  await screen.findByRole("alert");
  click("고치기 검토");
  expect(screen.getByText(/실제 폴더.*\/fixture\/worktree/)).toBeVisible();
  expect(button("확인")).toBeDisabled();
  fireEvent.click(screen.getByRole("checkbox", { name: /이 폴더에서 다른 작업/ }));
  await waitFor(() => expect(button("확인")).toBeEnabled());
  click("확인");
  click("저장");
  await waitFor(() => expect(saves()[1]?.pairs[0]).toMatchObject({ place: { path: "/alias " }, shared: true }));
});
test("each question names its tool and place and cancelling the second leaves the draft", async () => {
  const { later } = fakeClock();
  const { wire, onClose, saves } = await open({
    enabled: true,
    pairs: [
      pair,
      {
        ...pair,
        id: "t2",
        profile: "claude",
        name: "두번째",
        place: { kind: "project", projectId: "a", baseBranch: "main" },
      },
    ],
  });
  let round = 0;
  wire.answers["agents.set_delegation"] = () => {
    const { error } = trust(String(++round));
    return {
      error: {
        ...error,
        detail: {
          ...error.detail,
          folder: "/same",
          tool: round === 1 ? "Codex" : "Claude Code",
          location: round === 1 ? "directory" : "worktree",
        },
      },
    };
  };
  click("저장");
  await screen.findByText("Codex · 폴더");
  expect(screen.queryByText(/이 프로젝트에서 만드는/)).toBeNull();
  await later();
  click("이 폴더의 설정을 쓰고 저장");
  await screen.findByText("Claude Code · 작업 폴더");
  expect(screen.getByText(/이 프로젝트에서 만드는/)).toBeVisible();
  click("취소");
  await waitFor(() => expect(button("저장")).toBeEnabled());
  expect(onClose).not.toHaveBeenCalled();
  expect(saves()).toHaveLength(2);
});
test("refusals stay with their row and target names are unique", async () => {
  const { wire } = await open({ enabled: true, pairs: [pair, { ...pair, id: "t2", name: "시험" }] });
  wire.answers["agents.set_delegation"] = () => ({
    error: { code: "agents.pair_invalid", detail: { name: "검토", why: "changed" } },
  });
  click("저장");
  await screen.findByRole("alert");
  click("고치기 시험");
  fireEvent.change(screen.getByLabelText("이름"), { target: { value: "검토" } });
  expect(await screen.findByText(/이미 쓰는 이름/)).toBeVisible();
  expect(button("확인")).toBeDisabled();
  fireEvent.change(screen.getByLabelText("이름"), { target: { value: "시험 2" } });
  await waitFor(() => expect(button("확인")).toBeEnabled());
  click("확인");
  expect(screen.getByRole("alert")).toHaveTextContent("검토");
  click("빼기 시험 2");
  await waitFor(() => expect(button("대상 추가")).toHaveFocus());
  expect(button("다시 확인 검토")).toBeEnabled();
});

test("a late save cannot overwrite a newer header state", async () => {
  const wire = new StartWire({});
  wire.capabilities = support;
  wire.answers["agents.profiles"] = () => ({ result: { items: profiles } });
  wire.answers["agents.delegation"] = () => ({ result: { ...fresh, pairs: [pair] } });
  const task = chatTask("late");
  const feed = feedOf(wire.client, task.id);
  feed.accept(conversation(task.id, { delegates: true }));
  let cache: ReturnType<typeof useQueryClient> | undefined;
  function Header() {
    cache = useQueryClient();
    return <ChatHeader task={task} feed={feed} />;
  }
  render(
    <RpcProvider client={wire.client}>
      <Header />
    </RpcProvider>,
  );
  await userEvent.click(await screen.findByRole("button", { name: "작업 위임: 꺼짐" }, { timeout: 8000 }));
  fireEvent.click(await screen.findByRole("checkbox", { name: "작업 위임 켜기" }));
  click("저장");
  await waitFor(() => expect(wire.requests("agents.set_delegation")).toHaveLength(1));
  const key = ["agents.delegation", { id: task.id }];
  await act(async () => {
    cache!.setQueryData(key, { ...fresh, version: 4 });
    wire.reply("agents.set_delegation", { ...fresh, enabled: true, version: 3 });
  });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(cache!.getQueryData(key)).toMatchObject({ version: 4, enabled: false });
});

test("two changes to a target need a choice before acknowledging", async () => {
  const { wire, saves } = await open({ enabled: true, pairs: [pair] });
  await rename();
  compete(wire, [{ ...pair, name: "다른 쪽" }]);
  await screen.findByText("다른 창의 변경 유지");
  expect(button("바뀐 설정 확인")).toBeDisabled();
  click("다른 창의 변경 유지");
  click("바뀐 설정 확인");
  wire.answers["agents.set_delegation"] = () => ({ result: fresh });
  click("저장");
  await waitFor(() => expect(saves()[1]?.pairs).toMatchObject([{ name: "다른 쪽", confirm: false, id: "t1" }]));
});

test.each(["지우기", "그대로 두기"])(
  "a removal needs a decision after an invisible reconfirmation: %s",
  async (action) => {
    const rows = [pair, { ...pair, id: "t2", name: "시험" }];
    const { wire, saves } = await open({ enabled: true, pairs: rows });
    click("빼기 검토");
    compete(wire, rows);
    await screen.findByText("바뀐 설정 확인");
    expect(button("바뀐 설정 확인")).toBeDisabled();
    for (const name of ["지우기", "그대로 두기"]) expect(button(name)).toHaveAttribute("aria-pressed", "false");
    click(action);
    click("바뀐 설정 확인");
    wire.answers["agents.set_delegation"] = () => ({ result: fresh });
    click("저장");
    await waitFor(() => expect(saves()).toHaveLength(2));
    expect(saves()[1]?.pairs.map((p) => p.id)).toEqual(action === "지우기" ? ["t2"] : ["t1", "t2"]);
  },
);
test("a settings refusal can be checked again and saved without unrelated edits", async () => {
  const { wire, saves, onClose } = await open({ enabled: true, pairs: [pair] });
  wire.answers["agents.set_delegation"] = () => ({
    error: { code: "agents.pair_invalid", detail: { name: "검토", why: "settings", folder: null } },
  });
  click("저장");
  await screen.findByRole("alert");
  expect(button("저장")).toBeDisabled();
  click("다시 확인 검토");
  await waitFor(() => expect(button("확인")).toBeEnabled());
  click("확인");
  expect(screen.queryByRole("alert")).toBeNull();
  wire.answers["agents.set_delegation"] = () => ({ result: fresh });
  click("저장");
  await waitFor(() => expect(onClose).toHaveBeenCalledOnce());
  expect(saves()[1]?.pairs).toEqual([{ ...saves()[0]?.pairs[0], confirm: true, step: "edits" }]);
});
test("removing the eighth target returns focus after Add becomes available", async () => {
  const pairs = Array.from({ length: 8 }, (_, i) => ({ ...pair, id: "t" + i, name: "검토 " + (i + 1) }));
  await open({ enabled: true, pairs });
  expect(button("대상 추가")).toBeDisabled();
  await userEvent.click(button("빼기 검토 8"));
  await waitFor(() => expect(button("대상 추가")).toHaveFocus());
});
test("one directory prompt discloses worktree reuse by a second target", async () => {
  const { later } = fakeClock();
  const { wire, saves, onClose } = await open({
    enabled: true,
    pairs: [
      pair,
      { ...pair, id: "t2", name: "다른 대상", place: { kind: "project", projectId: "a", baseBranch: "main" } },
    ],
  });
  const { error } = trust("same");
  wire.answers["agents.set_delegation"] = (p) =>
    p.trust
      ? { result: fresh }
      : { error: { ...error, detail: { ...error.detail, tool: "Codex", location: "directory", worktree: true } } };
  click("저장");
  await screen.findByText("Codex · 폴더");
  expect(screen.getByText(/이 프로젝트에서 만드는 작업 폴더에도 같은 답을 씁니다/)).toBeVisible();
  await later();
  click("이 폴더의 설정을 쓰고 저장");
  await waitFor(() => expect(onClose).toHaveBeenCalledOnce());
  expect(saves().map((s) => s.trust?.digest)).toEqual([undefined, "same"]);
});
