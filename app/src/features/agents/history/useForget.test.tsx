import { useQueryClient } from "@tanstack/react-query";
import { act, cleanup, renderHook, screen, waitFor, within } from "@testing-library/react";
import { openTarget } from "../../../workbench/open";
import { resetWorkbench } from "../../../workbench/store";
import { useNotifications } from "../../notifications/store";
import { useCurrentProject } from "../../projects/store";
import { ProjectWire } from "../../projects/test-wire";
import { feedOf } from "../chat/feed";
import { openedOf } from "../chat/opened";
import { type DraftParts, useParts } from "../chat/parts/parts";
import { addFiles, uploadsOf } from "../chat/parts/upload";
import { readPlace, savePlace } from "../chat/places";
import { useQueueEdits } from "../chat/queueEditing";
import { forgetWindow, outAs, returning, returns, submission } from "../chat/submission";
import { answerRows, openFeed, rpcWrapper } from "../chat/testing";
import { draftOf, storedEdits, useDrafts } from "../detail/drafts";
import { useSeen } from "../detail/seen";
import { useStartDraft } from "../start/startDraft";
import { chatTask, conversation, task } from "../test-fixtures";
import { renderAgents, settle } from "../test-panes";
import { useAgentsUi } from "../ui";
import { useDeleted } from "./deleted";
import { forget, useForget } from "./useForget";

vi.mock("../../terminal/TerminalView", () => ({ TerminalView: () => <div /> }));

const HOUR_MS = 3600_000;
const place = { position: 3, offset: 0, last: 9, atMs: 1 };
const edit = { instruction: "i", original: "t:전", text: "고친 글" };
const stored = (name: string) => localStorage.getItem(name) ?? "";
const NAMES = [
  "devbox.agentDrafts",
  "devbox.chatPlaces",
  "devbox.chatPlaces.popout",
  "devbox.chatSubmits",
  "devbox.agentSeen",
];

/** All that a window and its storage keep of a task. */
function keep(id: string) {
  useDrafts.getState().write(id, `/${id} 쓰던 글`, { name: id, origin: "typed" });
  useQueueEdits.getState().set(id, edit);
  submission(id, "t:보낸 글", "queue");
  returning(id, `back-${id}`, "돌아오는 글");
  savePlace(id, false, place);
  savePlace(id, true, place);
  useSeen.getState().mark(id, "src/비밀.ts", `sha256:${"0".repeat(64)}`);
  useAgentsUi.getState().setDetailTab(id, "files");
  openedOf(id).set("1:0", true);
}

beforeEach(() => {
  localStorage.clear();
  resetWorkbench();
  forgetWindow();
  useDrafts.setState({ text: {}, marks: {}, revisions: {}, added: {} });
  useQueueEdits.setState({ edits: {} });
  useParts.setState({ parts: {} });
  useDeleted.setState(new Set<string>(), true);
  useSeen.setState({ entries: {} });
  useAgentsUi.setState({ detailTabs: {} });
  useAgentsUi.getState().resetFilter();
  useCurrentProject.setState({ id: undefined, unlinked: false });
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

test.each([false, true])("deletion while offline detaches a saved continuation, failed write %s", async (failed) => {
  useStartDraft.getState().save({
    kind: "directory",
    requestId: "r",
    title: "내 제목",
    prompt: "내 지시",
    past: { task: "offline" },
    path: "",
    projectId: null,
    branch: null,
    baseBranch: "",
    profile: "codex",
    chosen: { codex: { model: "source-model" } },
  });
  if (failed) {
    const write = vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
      throw new Error("storage full");
    });
    try {
      useStartDraft.getState().save({ ...useStartDraft.getState().draft!, prompt: "내 지시 추가" });
    } finally {
      write.mockRestore();
    }
  }
  const { wire, asked } = mount();
  await asked(1);
  expect(wire.request("agents.deleted").params).toEqual({ ids: ["offline"] });
  await act(async () => wire.reply("agents.deleted", { ids: ["offline"] }));
  const draft = useStartDraft.getState().draft;
  expect(draft).toMatchObject({
    title: "내 제목",
    prompt: failed ? "내 지시 추가" : "내 지시",
    kind: "directory",
    path: "",
    profile: null,
  });
  expect(stored("devbox.startDraft")).not.toMatch(/offline|source-model|past/);
  useStartDraft.getState().clear();
});

function mount() {
  const wire = new ProjectWire();
  const view = renderHook(() => useForget(), { wrapper: rpcWrapper(wire) });
  const asked = (count: number) => waitFor(() => expect(wire.requests("agents.deleted")).toHaveLength(count));
  return { wire, view, asked };
}
const tell = (wire: ProjectWire, ids: string[]) =>
  act(async () => {
    const sub = wire.sent.find(({ type, topic }) => type === "subscribe" && topic === "agents.history_deleted")!;
    wire.deliver({ type: "event", subId: sub.id, rev: "9", payload: { ids } });
  });

function expectKept(id: string) {
  expect(draftOf(id)).toMatchObject({ text: `/${id} 쓰던 글`, command: id, version: 1 });
  expect(useQueueEdits.getState().edits[id]).toEqual(edit);
  expect(storedEdits()[id]).toEqual(edit);
  expect(outAs(id, "t:보낸 글")).toBeDefined();
  expect(returns(id)).toHaveLength(1);
  expect(readPlace(id, false)).toEqual(place);
  expect(readPlace(id, true)).toEqual(place);
  expect(useAgentsUi.getState().detailTabs[id]).toBe("files");
  expect(openedOf(id).size).toBe(1);
}
function expectGone(id: string) {
  expect(draftOf(id)).toEqual({ text: "", command: undefined, origin: "typed", late: undefined, version: 0 });
  expect(useQueueEdits.getState().edits[id]).toBeUndefined();
  expect(outAs(id, "t:보낸 글")).toBeUndefined();
  expect(returns(id)).toEqual([]);
  expect(useAgentsUi.getState().detailTabs[id]).toBeUndefined();
  expect(Object.keys(useSeen.getState().entries).join()).not.toContain(id);
  expect(openedOf(id).size).toBe(0);
  for (const name of NAMES) expect(stored(name), name).not.toContain(id);
}

test("drafts_go_with_the_record", async () => {
  for (const id of ["gone-1", "gone-2", "stays"]) keep(id);
  const { wire, asked } = mount();
  // An app that was off, or whose connection was lost, asks for all it still holds.
  await asked(1);
  const ids = (wire.request("agents.deleted").params as { ids: string[] }).ids;
  expect([...ids].sort()).toEqual(["gone-1", "gone-2", "stays"]);
  await act(async () => wire.reply("agents.deleted", { ids: [] }));
  for (const id of ids) expectKept(id);
  // Another window deleted one.
  await tell(wire, ["gone-1"]);
  expectGone("gone-1");
  expectKept("gone-2");
  expectKept("stays");
  // One was deleted while there was no connection.
  await act(async () => wire.close());
  await act(async () => wire.connect());
  await asked(2);
  expect((wire.request("agents.deleted", -1).params as { ids: string[] }).ids).not.toContain("gone-1");
  await act(async () => wire.reply("agents.deleted", { ids: ["gone-2"] }));
  expectGone("gone-2");
  expectKept("stays");
});

test("deletion finds even a task with only an uninserted file and drops that file", async () => {
  const id = "pending-text";
  const { wire, asked } = mount();
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  const file = new File(["본문"], "file.txt");
  for (const task of [id, "elsewhere"]) addFiles(wire.client, chatTask(task), conversation(task).features, [file]);
  await waitFor(() => expect(uploadsOf(id)[0]?.text).toBe("본문"));
  await act(async () => wire.close());
  await act(async () => wire.connect());
  await asked(1);
  expect(wire.request("agents.deleted", -1).params).toMatchObject({ ids: expect.arrayContaining([id, "elsewhere"]) });
  await act(async () => wire.reply("agents.deleted", { ids: [id] }));
  expect(uploadsOf(id)).toEqual([]);
  expect(uploadsOf("elsewhere")).toHaveLength(1);
});

test.each(["notice", "restart"])("quotes_go_with_the_record (%s)", async (way) => {
  const saved = `parts-${way}`;
  const local = `unsaved-${way}`;
  const other = "keep-parts";
  const parts = (id: string): DraftParts => ({
    images: [{ id, name: `${id}.png`, mime: "image/png", size: 5 }],
    pending: [],
    quotes: [{ id, source: { kind: "terminal", title: id }, text: id, masked: 0, note: "", atMs: 1 }],
  });
  const add = (id: string) => useParts.getState().change(id, () => parts(id));
  add(other);
  add(saved);
  if (way === "restart") {
    // Only storage knows this task. It has no text draft.
    useParts.setState({ parts: { [other]: parts(other) } });
  }
  vi.spyOn(Storage.prototype, "setItem").mockImplementationOnce(() => {
    throw new Error("full");
  });
  add(local);
  expect(useParts.getState().parts[local]).toEqual(parts(local));
  expect(JSON.parse(stored("devbox.agentParts"))).toEqual({ [saved]: parts(saved), [other]: parts(other) });
  const { wire, asked } = mount();
  const ids = [saved, local];
  if (way === "restart") {
    await asked(1);
    const request = wire.request("agents.deleted").params as { ids: string[] };
    expect(request.ids.sort()).toEqual([saved, local, other].sort());
    await act(async () => wire.reply("agents.deleted", { ids }));
  } else {
    await settle();
    await tell(wire, ids);
  }
  const remaining = { [other]: parts(other) };
  expect(useParts.getState().parts).toEqual(remaining);
  expect(JSON.parse(stored("devbox.agentParts"))).toEqual(remaining);
  // A selection made before deletion may arrive after the notice or reply.
  for (const id of ids) add(id);
  expect(useParts.getState().parts).toEqual(remaining);
  expect(JSON.parse(stored("devbox.agentParts"))).toEqual(remaining);
});

test("nothing goes when the question fails, and it is asked again", async () => {
  keep("gone-a");
  const { wire, asked } = mount();
  await asked(1);
  await act(async () => wire.fail("agents.deleted"));
  expectKept("gone-a");
  await act(async () => wire.close());
  expectKept("gone-a");
  await act(async () => wire.connect());
  await asked(2);
  await act(async () => wire.reply("agents.deleted", { ids: ["gone-a"] }));
  expectGone("gone-a");
});

test("asks for 500 at once, and for nothing when nothing is held", async () => {
  const empty = mount();
  await settle();
  await settle();
  expect(empty.wire.requests("agents.deleted")).toHaveLength(0);
  empty.view.unmount();
  const text = Object.fromEntries(Array.from({ length: 501 }, (_, i) => [`t${i}`, "글"]));
  localStorage.setItem("devbox.agentDrafts", JSON.stringify({ state: { text, marks: {} }, version: 0 }));
  const { wire, asked } = mount();
  await asked(1);
  await act(async () => wire.reply("agents.deleted", { ids: ["t3"] }));
  await asked(2);
  const sizes = wire.requests("agents.deleted").map(({ params }) => (params as { ids: string[] }).ids.length);
  expect(sizes).toEqual([500, 1]);
  expect(JSON.parse(stored("devbox.agentDrafts")).state.text).toHaveProperty("t3");
  await act(async () => wire.reply("agents.deleted", { ids: [] }));
  expect(JSON.parse(stored("devbox.agentDrafts")).state.text).not.toHaveProperty("t3");
  expect(Object.keys(JSON.parse(stored("devbox.agentDrafts")).state.text)).toHaveLength(500);
});

test("a failed second batch leaves all 501 drafts alone", async () => {
  const text = Object.fromEntries(Array.from({ length: 501 }, (_, i) => [`t${i}`, "글"]));
  const before = JSON.stringify({ state: { text, marks: {} }, version: 0 });
  localStorage.setItem("devbox.agentDrafts", before);
  const { wire, asked } = mount();
  await asked(1);
  await act(async () => wire.reply("agents.deleted", { ids: ["t3"] }));
  await asked(2);
  await act(async () => wire.fail("agents.deleted"));
  expect(JSON.parse(stored("devbox.agentDrafts")).state.text).toHaveProperty("t3");
  expect(stored("devbox.agentDrafts")).toBe(before);
});

test("a reconnect answer from a connection that just closed is ignored", async () => {
  keep("just-closed");
  const { wire, asked } = mount();
  await asked(1);
  await act(async () => {
    wire.reply("agents.deleted", { ids: ["just-closed"] });
    wire.close();
  });
  expectKept("just-closed");
});

test("forgetting keeps the latest marks from another window", () => {
  const old = `sha256:${"0".repeat(64)}`;
  const fresh = `sha256:${"1".repeat(64)}`;
  useSeen.getState().mark("gone", "a", old);
  useSeen.getState().mark("other", "b", old);
  const saved = JSON.parse(stored("devbox.agentSeen"));
  saved.state.entries[JSON.stringify(["other", "b"])] = fresh;
  saved.state.entries[JSON.stringify(["new", "c"])] = fresh;
  saved.state.entries.invalid = fresh;
  localStorage.setItem("devbox.agentSeen", JSON.stringify(saved));
  forget(["gone"]);
  const remaining = { [JSON.stringify(["other", "b"])]: fresh, [JSON.stringify(["new", "c"])]: fresh };
  expect(JSON.parse(stored("devbox.agentSeen")).state.entries).toEqual(remaining);
  expect(useSeen.getState().entries).toEqual(remaining);
});

test("what is written in another task is not touched", async () => {
  keep("a");
  keep("b");
  const { wire } = mount();
  await settle();
  const told: string[] = [];
  const off = useDrafts.subscribe((now, before) => {
    if (now.text.b !== before.text.b || now.revisions.b !== before.revisions.b) told.push("b");
  });
  // Written in this window and not stored yet, as while a syllable is composed.
  useDrafts.setState(({ text }) => ({ text: { ...text, b: "하" } }));
  told.length = 0;
  await tell(wire, ["a"]);
  off();
  expect(told).toEqual([]);
  expect(draftOf("b").text).toBe("하");
});

test("a place is not written again by the list that closes", () => {
  savePlace("late", false, place);
  forget(["late"]);
  savePlace("late", false, place);
  savePlace("late", true, place);
  expect(readPlace("late", false)).toBeUndefined();
  expect(readPlace("late", true)).toBeUndefined();
});

test("the conversations held of it are let go", async () => {
  const { wire } = mount();
  await settle();
  const resting = feedOf(wire.client, "a");
  const drawn = feedOf(wire.client, "b");
  const letGo = resting.retain();
  await openFeed(wire, "a", answerRows(1, 2));
  letGo();
  const leave = drawn.retain();
  await tell(wire, ["a", "b"]);
  expect(feedOf(wire.client, "a")).not.toBe(resting);
  // As long as it is drawn it is the same one: another one would read again.
  expect(feedOf(wire.client, "b")).toBe(drawn);
  leave();
  expect(feedOf(wire.client, "b")).not.toBe(drawn);
});

const closed = (id: string) => ({ ...task(id, "closed", Date.now() - HOUR_MS), closedHow: "ended" as const });
const list = () => screen.getByRole("complementary", { name: "목록" });
const row = (id: string) => within(list()).queryByRole("button", { name: new RegExp(`^작업 ${id}(?! 메뉴)`) });

test("a deletion strips cached history before refresh and invalidates open cleanup lists", async () => {
  const wire = new ProjectWire();
  const { result } = renderHook(
    () => {
      useForget();
      return useQueryClient();
    },
    { wrapper: rpcWrapper(wire) },
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  const client = result.current;
  const key = ["agents.history", { text: "기록" }];
  const cleanupKey = ["agents.cleanup_candidates", { projectId: "a" }];
  client.setQueryData(key, {
    pages: [{ items: [{ id: "purge", title: "지운 답" }, { id: "keep" }] }],
    pageParams: [null],
  });
  client.setQueryData(cleanupKey, { branches: ["old"] });
  const detailKeys = (id: string) => [
    ["agents.plan", { id, source: "user", version: null }],
    ["agents.plan", { id, source: "tool", version: 7 }],
    ["agents.outline", { id, before: 77 }],
    ["agents.outline", { id, before: null }],
    ["agents.criteria", { id }],
    ["agents.pin_detail", { kind: "task", id }],
  ];
  for (const queryKey of [...detailKeys("purge"), ...detailKeys("keep")])
    client.setQueryData(queryKey, { label: "selected" });
  const pin = ["agents.pin_detail", { kind: "run", id: "purge" }];
  client.setQueryData(pin, { label: "different owner" });
  await tell(wire, ["purge"]);
  expect(client.getQueryData(key)).toMatchObject({ pages: [{ items: [{ id: "keep" }] }] });
  expect(client.getQueryState(cleanupKey)?.isInvalidated).toBe(true);
  for (const queryKey of detailKeys("purge")) expect(client.getQueryData(queryKey)).toBeUndefined();
  for (const queryKey of detailKeys("keep")) expect(client.getQueryData(queryKey)).toEqual({ label: "selected" });
  expect(client.getQueryData(pin)).toEqual({ label: "different owner" });
});

test("notice-only tasks are checked on reconnect and deleted notices stay gone after late deliveries", async () => {
  const notice = {
    key: "agent:old",
    kind: "agent" as const,
    id: "old",
    title: "지운 제목",
    body: "지운 답",
    attention: { atMs: 4 },
  };
  const store = useNotifications.getState();
  store.push(notice);
  store.push({ kind: "run", key: "run:old", id: "old", title: "남길 제목", body: "남길 답" });
  const stale = stored("devbox.notifications");
  const { wire, asked } = mount();
  await asked(1);
  expect(wire.request("agents.deleted").params).toMatchObject({ ids: expect.arrayContaining(["old"]) });
  await act(async () => wire.reply("agents.deleted", { ids: ["old"] }));
  expect(stored("devbox.notifications")).not.toContain("지운");
  localStorage.setItem("devbox.notifications", stale);
  window.dispatchEvent(new StorageEvent("storage", { key: "devbox.notifications" }));
  store.push(notice);
  expect(useNotifications.getState().items.map((item) => item.key)).toEqual(["run:old"]);
  expect(useNotifications.getState().unread).toBe(1);
  expect(stored("devbox.notifications")).not.toContain("지운");
  store.clear();
});

test("the_list_of_another_window_forgets_it", async () => {
  const items = [task("a"), closed("c")];
  const { wire } = await renderAgents(items);
  await waitFor(() => expect(row("c")).toBeInTheDocument());
  const before = wire.requests("agents.list").length;
  wire.handlers["agents.list"] = () => ({ rev: "9", items: [items[0]] });
  await tell(wire, ["c"]);
  await waitFor(() => expect(row("c")).toBeNull());
  expect(row("a")).toBeInTheDocument();
  expect(wire.requests("agents.list")).toHaveLength(before + 1);
  // The window that deleted it hears it twice: from the answer and from the notice.
  act(() => forget(["c"]));
  await settle();
  expect(wire.requests("agents.list")).toHaveLength(before + 1);
});

test("an_unknown_task_keeps_its_draft", async () => {
  // As after connecting to another Devbox, which has other tasks.
  keep("elsewhere");
  const { wire } = await renderAgents([]);
  delete wire.handlers["agents.get"];
  await waitFor(() => expect(wire.requests("agents.deleted")).toHaveLength(1));
  await act(async () => wire.reply("agents.deleted", { ids: [] }));
  await act(async () => void openTarget({ kind: "agent", id: "elsewhere" }));
  await waitFor(() => expect(wire.requests("agents.get")).toHaveLength(1));
  await act(async () =>
    wire.deliver({
      type: "response",
      id: wire.request("agents.get", -1).id,
      error: { code: "agents.not_found", detail: { id: "elsewhere" } },
    }),
  );
  await waitFor(() => expect(wire.requests("agents.deleted")).toHaveLength(2));
  await act(async () => wire.reply("agents.deleted", { ids: [] }));
  expect(await screen.findByRole("alert")).toHaveTextContent("에이전트 작업을 찾을 수 없습니다");
  expectKept("elsewhere");
});
