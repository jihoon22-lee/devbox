import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { AttachPiece } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { refuseFileDrops } from "../../../shell/fileDrop";
import { resetWorkbench } from "../../../workbench/store";
import { ProjectWire } from "../../projects/test-wire";
import { useDrafts, useSending } from "../detail/drafts";
import * as limits from "../limits";
import { chatTask, conversation } from "../test-fixtures";
import { renderAgents } from "../test-panes";
import { ChatTab } from "./ChatTab";
import { feedOf } from "./feed";
import { partsOf, useParts } from "./parts/parts";
import { restore } from "./queueReturns";
import { forgetWindow, intoDraft, returning } from "./submission";
import { answerMask, button, row as instruction, mount, turn } from "./test-composer";
import { fakeLayout } from "./test-layout";
import { mountTab } from "./test-tab";
import { composeText, requestRow, row, sizedList, timelinePage, typeText } from "./testing";

vi.mock("../../terminal/TerminalView", () => ({ TerminalView: () => null }));

const features = { ...conversation("c").features, images: true, steer: true };
const image = { id: "one", name: "one.png", size: 8, mime: "image/png" };
const file = new File([new Uint8Array([137, 80, 78, 71, 13, 10, 26, 10])], image.name);
const ready = () => useParts.getState().change("c", (now) => ({ ...now, images: [image] }));
const paste = (box: Element) => fireEvent.paste(box, { clipboardData: { files: [file], getData: () => "" } });
const pick = () => fireEvent.change(document.querySelector('input[type="file"]')!, { target: { files: [file] } });
beforeEach(() => {
  localStorage.clear();
  forgetWindow();
  useDrafts.setState({ text: {}, marks: {}, revisions: {} });
  useSending.setState({ keys: {} });
  useParts.setState({ parts: {} });
  sizedList({ width: 800, height: 700, row: 100 });
});
afterEach(cleanup);

function quote(id: string) {
  useParts.getState().change("c", (now) => ({
    ...now,
    quotes: [...now.quotes, { id, text: id, masked: 0, note: "", atMs: 1, source: { kind: "file", path: "a" } }],
  }));
}
test.each([false, true])(
  "an in-flight selection in another window only permits the original request, local fallback %s",
  async (fallback) => {
    ready();
    const chat = await mount({ state: { features } });
    chat.type("원문");
    if (fallback) {
      const storage = vi.spyOn(Storage.prototype, "setItem").mockImplementationOnce(() => {
        throw new Error("quota");
      });
      returning("elsewhere", "lost", "임시");
      storage.mockRestore();
    }
    // A separate submission store with the same storage and no shared useSending flag.
    vi.resetModules();
    const other = await import("./submission");
    let release = () => {};
    const pending = other.post({ id: "c", missed: () => {} }, other.outgoing("c"), "queue", async () => {
      await new Promise<void>((resolve) => {
        release = resolve;
      });
      return undefined;
    });
    const record = JSON.parse(localStorage.getItem("devbox.chatSubmits")!).sent[0];
    chat.type("고친 글");
    await act(async () => chat.press());
    expect(chat.wire.requests("agents.submit")).toHaveLength(0);
    chat.type("원문");
    chat.press();
    expect(await screen.findByRole("alert")).toHaveTextContent("결과 확인 필요");
    expect(chat.wire.requests("agents.submit")).toHaveLength(0);
    chat.become({ features, turn });
    chat.press();
    await chat.sent(1);
    expect(chat.params()).toMatchObject({ requestId: record.requestId, how: { type: "queue" } });
    expect(chat.params().content).toEqual({ type: "text", text: "원문", images: ["one"] });
    release();
    await pending;
    const changed = other.outgoing("c");
    changed.content = { type: "text", text: "고친 글", images: ["one"] };
    expect(other.checking("c", changed)).toBe(true);
    await chat.refuse("agents.turn_running");
    expect(other.checking("c", changed)).toBe(false);
  },
);
test("a shared selection stays put if its request cannot be recorded", async () => {
  ready();
  const chat = await mount({ state: { features } });
  chat.type("글");
  const original = Storage.prototype.setItem;
  const writes = vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, key, value) {
    if (key === "devbox.chatSubmits") throw new Error("quota");
    original.call(this, key, value);
  });
  try {
    chat.press();
    await act(async () => {});
    expect(chat.wire.requests("agents.submit")).toHaveLength(0);
    expect(chat.text()).toBe("글");
    expect(partsOf("c").images).toEqual([image]);
    expect(screen.getByRole("alert")).toHaveTextContent("저장");
  } finally {
    writes.mockRestore();
  }
  chat.press();
  await chat.sent(1);
});

const unsure = "앞에 보낸 지시가 닿았는지 확인하지 못했습니다. 다시 보내면 그림이나 인용이 두 번 갈 수 있습니다.";
test.each(["image", "quote", "late arrival"])("a lost answer shows one warning after reconnect: %s", async (kind) => {
  ready();
  quote("first");
  const wire = await mountTab({ features });
  typeText("설명");
  fireEvent.click(button(/^보내기/));
  await answerMask(wire);
  await waitFor(() => expect(wire.requests("agents.submit")).toHaveLength(1));
  const original = wire.request("agents.submit").params as { requestId: string };
  await act(async () => wire.close());
  expect(Object.keys(localStorage).some((key) => key.startsWith("devbox.chatAttempt."))).toBe(false);
  act(() =>
    useParts
      .getState()
      .sent("c", kind === "image" ? { images: [], quotes: ["first"] } : { images: ["one"], quotes: [] }),
  );
  await act(async () => wire.connect());
  await waitFor(() => expect(wire.requests("agents.conversation").length).toBeGreaterThan(1));
  await act(async () => wire.reply("agents.conversation", conversation("c", { features })));
  await waitFor(() => expect(wire.requests("agents.timeline").length).toBeGreaterThan(1));
  expect(screen.getByText(unsure)).toBeVisible();
  await act(async () => wire.reply("agents.timeline", timelinePage([], 1)));
  if (wire.requests("agents.timeline").length > 2)
    await act(async () => wire.reply("agents.timeline", timelinePage([], 1)));
  expect(await screen.findByText(unsure)).toBeInTheDocument();
  if (kind === "late arrival") {
    await wire.become({
      features,
      queue: { items: [instruction(original.requestId, { state: "queued" })], paused: null, direct: null },
    });
    expect(screen.queryByText(unsure)).toBeNull();
    expect(partsOf("c").quotes).toEqual([]);
    return;
  }
  expect(button(/^보내기/)).not.toHaveAttribute("aria-disabled", "true");
  fireEvent.click(button(/^보내기/));
  if (kind === "quote") await answerMask(wire, 2);
  await waitFor(() => expect(wire.requests("agents.submit")).toHaveLength(2));
  expect(wire.request("agents.submit", 1).params).not.toMatchObject({ requestId: original.requestId });
  expect(screen.queryByText(unsure)).toBeNull();
  await act(async () => wire.fail("agents.submit"));
});

test("a live attempt renews but a closed window stops blocking after 30 seconds", async () => {
  ready();
  const chat = await mount({ state: { features } });
  chat.type("처음");
  vi.resetModules();
  const other = await import("./submission");
  vi.useFakeTimers();
  let release = () => {};
  const pending = other.post({ id: "c", missed: () => {} }, other.outgoing("c"), "queue", async () => {
    await new Promise<void>((resolve) => {
      release = resolve;
    });
    return undefined;
  });
  try {
    act(() => {
      window.dispatchEvent(new StorageEvent("storage", { key: "devbox.chatSubmits" }));
    });
    chat.type("다음");
    const send = () => button(/^보내기/);
    expect(send()).toHaveAttribute("aria-disabled", "true");
    const key = Object.keys(localStorage).find((k) => k.startsWith("devbox.chatAttempt."))!;
    const startedMs = Date.now();
    await act(async () => vi.advanceTimersByTimeAsync(10000));
    expect(JSON.parse(localStorage.getItem(key)!)).toMatchObject({ startedMs, renewedMs: startedMs + 10000 });
    await act(async () => vi.advanceTimersByTimeAsync(30000));
    expect(send()).toHaveAttribute("aria-disabled", "true");
    other.forgetWindow();
    await act(async () => vi.advanceTimersByTimeAsync(29999));
    expect(send()).toHaveAttribute("aria-disabled", "true");
    await act(async () => vi.advanceTimersByTimeAsync(1));
    expect(send()).not.toHaveAttribute("aria-disabled", "true");
  } finally {
    release();
    await pending;
    vi.useRealTimers();
  }
});

test("an open confirmation does not renew a call", async () => {
  ready();
  fakeLayout();
  const chat = await mount({ state: { features, process: "off" } });
  chat.type("처음");
  chat.press();
  await chat.sent(1);
  await act(async () =>
    chat.wire.deliver({
      type: "response",
      id: chat.wire.request("agents.submit").id,
      error: {
        code: "agents.folder_trust",
        detail: { folder: "/fixture/worktree", files: [".mcp.json"], more: 0, digest: "d", without: true, note: null },
      },
    }),
  );
  vi.resetModules();
  const other = await import("./submission");
  const changed = other.outgoing("c");
  changed.content = { type: "text", text: "새 글", images: ["one"] };
  expect(other.checking("c", changed)).toBe(false);
  await act(async () => fireEvent.click(button(/^취소$/)));
});

test.each(["add", "remove"])("a deferred press ignores a selection change during composition: %s", async (kind) => {
  if (kind === "remove") ready();
  const chat = await mount({ state: { features } });
  chat.type("한ㄱ");
  fireEvent.compositionStart(chat.box());
  fireEvent.keyDown(chat.box(), { key: "Enter", ctrlKey: true, isComposing: true });
  act(() => {
    if (kind === "add") quote("later");
    else useParts.getState().sent("c", { images: ["one"], quotes: [] });
  });
  fireEvent.compositionEnd(chat.box());
  composeText("글", 1);
  fireEvent.keyUp(chat.box(), { key: "Enter" });
  await act(async () => new Promise((resolve) => setTimeout(resolve, 10)));
  expect(chat.wire.requests("agents.submit")).toHaveLength(0);
  expect(chat.text()).toBe("한글");
  chat.press();
  if (kind === "add") await answerMask(chat.wire);
  await chat.sent(1);
  expect(chat.params().content).toMatchObject({ text: expect.stringContaining("한글") });
});
test.each([false, true])("a late arrival never clears retyped words, reload %s", async (reload) => {
  ready();
  const chat = await mount({ state: { features } });
  chat.type("설명해 줘");
  chat.press();
  await chat.sent(1);
  const old = chat.params();
  await chat.lose();
  chat.type("딴 글");
  chat.type("설명해 줘");
  act(() => useParts.getState().change("c", (now) => ({ ...now, images: [{ ...image, id: "new" }] })));
  if (reload) forgetWindow();
  chat.become({
    features,
    queue: {
      items: [instruction(old.requestId, { content: old.content, state: "queued" })],
      paused: null,
      direct: null,
    },
  });
  expect(chat.text()).toBe("설명해 줘");
  expect(partsOf("c").images.map((i) => i.id)).toEqual(["new"]);
});
test("a return below the fold reads metadata in order and keeps previews lazy", async () => {
  vi.stubGlobal(
    "IntersectionObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
  try {
    ready();
    intoDraft("c", "글", undefined, ["a", "b"]);
    const chat = await mount({ state: { features } });
    for (const [index, id] of ["a", "b"].entries()) {
      await waitFor(() => expect(chat.wire.requests("agents.attachment")).toHaveLength(index + 1));
      expect(chat.wire.request("agents.attachment", -1).params).toEqual({ id: "c", image: id });
      await act(async () =>
        chat.wire.reply("agents.attachment", { image: { ...image, id, name: id + ".png" }, data: "AAAA" }),
      );
    }
    expect(partsOf("c").images.map((i) => i.name)).toEqual(["one.png", "a.png", "b.png"]);
    expect(document.querySelector("[data-image] img")).toBeNull();
    chat.press();
    await chat.sent(1);
    expect(chat.params().content).toMatchObject({ images: ["one", "a", "b"] });
  } finally {
    vi.unstubAllGlobals();
  }
});
test("files before the first conversation answer follow the original task", async () => {
  const wire = new ProjectWire();
  const tab = (id: string) => (
    <RpcProvider client={wire.client}>
      <ChatTab task={chatTask(id)} />
    </RpcProvider>
  );
  const view = render(tab("c"));
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  const box = screen.getByLabelText("에이전트에게 보낼 지시");
  paste(box);
  fireEvent.paste(box, { clipboardData: { files: [file], getData: () => "글" } });
  fireEvent.drop(document.querySelector("[data-chat]")!, { dataTransfer: { types: ["Files"], files: [file] } });
  expect(wire.requests("agents.attach")).toHaveLength(0);
  view.rerender(tab("d"));
  act(() => feedOf(wire.client, "d").accept(conversation("d", { features })));
  expect(wire.requests("agents.attach")).toHaveLength(0);
  act(() => feedOf(wire.client, "c").accept(conversation("c", { features })));
  await waitFor(() => expect(wire.requests("agents.attach")).toHaveLength(1));
  expect(wire.request("agents.attach").params).toMatchObject({ id: "c" });
  view.rerender(tab("c"));
  expect(document.querySelectorAll("[data-image]")).toHaveLength(3);
  expect(button(/^보내기/)).toHaveAttribute("aria-disabled", "true");
  expect(useDrafts.getState().text.c).toBe("글");
});
test("opening and reconnecting clean up waiting images", async () => {
  const chat = await mount({ state: { features } });
  for (const count of [1, 2]) {
    if (count === 2) await chat.lose();
    await waitFor(() => expect(chat.wire.requests("agents.attachments")).toHaveLength(count));
    await act(async () => chat.wire.reply("agents.attachments", { images: ["lost" + count] }));
    expect(chat.wire.request("agents.attachment_remove", -1).params).toEqual({ id: "c", image: "lost" + count });
    await act(async () => chat.wire.reply("agents.attachment_remove", {}));
  }
});
test("nothing_goes_out_while_an_image_is_loading", async () => {
  const chat = await mount({ state: { features } });
  chat.type("읽기");
  paste(chat.box());
  chat.press();
  fireEvent.click(button(/^보내기/));
  expect(screen.getByText("그림을 올리는 중입니다")).toBeInTheDocument();
  chat.become({ features, turn });
  expect(button(/^전송 예약/)).toHaveAttribute("aria-disabled", "true");
  fireEvent.click(button(/^전송 예약/));
  chat.press();
  expect(chat.wire.requests("agents.submit")).toHaveLength(0);
});
test("a_refused_send_keeps_text_and_images", async () => {
  ready();
  const chat = await mount({ state: { features } });
  chat.type("그림");
  chat.press();
  await chat.sent(1);
  expect(chat.params().content).toEqual({ type: "text", text: "그림", images: ["one"] });
  await chat.refuse("agents.image_missing");
  expect(chat.text()).toBe("그림");
  expect(partsOf("c").images).toEqual([image]);
  chat.become({ features, turn });
  expect(screen.queryByText("지금 개입")).toBeNull();
  chat.press();
  await chat.sent(2);
  await chat.lose();
  chat.press();
  await chat.sent(3);
  expect(chat.params()).toEqual(chat.params(1));
  await chat.answer();
  expect(partsOf("c").images).toEqual([]);
});
test("an_image_goes_only_to_its_task", async () => {
  const chat = await mount({ state: { features } });
  pick();
  chat.show({ task: chatTask("d"), state: { features } });
  await waitFor(() => expect(chat.wire.requests("agents.attach")).toHaveLength(1));
  const { id, image: key } = chat.wire.request("agents.attach").params as AttachPiece;
  expect(id).toBe("c");
  await act(async () => chat.wire.reply("agents.attach", { received: 8, done: { ...image, id: key } }));
  expect(partsOf("c").images[0]?.id).toBe(key);
  chat.type("다른 글");
  chat.press();
  await chat.sent(1);
  expect(chat.params().content).toEqual({ type: "text", text: "다른 글" });
});
test("a_quote_added_meanwhile_is_sent_once", async () => {
  const add = (text: string) =>
    useParts.getState().change("c", (now) => ({
      ...now,
      quotes: [...now.quotes, { text, id: text, note: "", masked: 0, atMs: 1, source: { kind: "file", path: "a" } }],
    }));
  add("하나");
  const chat = await mount();
  chat.type("처음");
  chat.press();
  await answerMask(chat.wire);
  await chat.sent(1);
  expect(chat.params().content).toMatchObject({ text: expect.stringContaining("하나") });
  act(() => add("둘"));
  await chat.answer();
  chat.type("다음");
  chat.press();
  await answerMask(chat.wire, 2);
  await chat.sent(2);
  expect(chat.params().content).toMatchObject({ text: expect.stringContaining("둘") });
  expect(chat.params().content).toMatchObject({ text: expect.not.stringContaining("하나") });
  await chat.answer();
  expect(partsOf("c").quotes).toEqual([]);
});
test("a_tool_without_images_says_why", async () => {
  const chat = await mount();
  pick();
  await screen.findByText(/는 그림을 받지 않습니다\./);
  chat.type("그대로");
  chat.press();
  await chat.sent(1);
  expect(chat.wire.requests("agents.attach")).toHaveLength(0);
});
test("a_file_is_taken_only_by_the_conversation", async () => {
  fakeLayout();
  const end = refuseFileDrops(window);
  try {
    const wire = await mountTab(
      { features, requests: [2] },
      chatTask("c"),
      timelinePage([row(1, { kind: "user", text: "처음" }), requestRow(2)], 1),
    );
    const drop = (el: Element) => fireEvent.drop(el, { dataTransfer: { types: ["Files"], files: [file] } });
    const pane = document.querySelector("[data-chat]")!;
    resetWorkbench();
    const list = await renderAgents([chatTask("listed")]);
    expect(drop(screen.getByRole("complementary", { name: "목록" }))).toBe(false);
    expect(list.wire.requests("agents.attach")).toHaveLength(0);
    list.view.unmount();
    expect(drop(pane.querySelector('[data-card="waiting"] [data-request]')!)).toBe(false);
    expect(drop(pane)).toBe(false);
    await waitFor(() => expect(wire.requests("agents.attach")).toHaveLength(1));
    expect(wire.request("agents.attach").params).toMatchObject({ id: "c", image: partsOf("c").pending[0]!.id });
    wire.show(<ChatTab task={chatTask("c", "closed")} />);
    expect(drop(document.querySelector("[data-chat]")!)).toBe(false);
    expect(wire.requests("agents.attach")).toHaveLength(1);
  } finally {
    end();
  }
});
test.each([true, false])("a_failed_picture_says_that_it_stays, handover %s", async (handover) => {
  const flags: { readonly HANDOVER: boolean } = limits;
  vi.spyOn(flags, "HANDOVER", "get").mockReturnValue(handover);
  const notice = { kind: "notice" as const, code: "turnFailed" as const, level: "error" as const, text: "" };
  const wire = await mountTab(
    { features, tool: "codex" },
    { ...chatTask("c"), profile: "codex" },
    timelinePage(
      [
        row(1, { kind: "user", text: "처음", images: [image] }, { turn: "a" }),
        row(2, notice, { turn: "a" }),
        row(3, { kind: "user", text: "다음" }, { turn: "b" }),
        row(4, notice, { turn: "b" }),
      ],
      1,
    ),
  );
  expect(screen.getAllByText(/그림이 Codex의 기록에 남아/)).toHaveLength(1);
  expect(
    screen
      .getByText(/그림이 Codex의 기록에 남아/)
      .textContent?.endsWith(
        handover ? "그때는 [다른 도구로 인계]로 새 대화를 시작하세요." : "그때는 새 대화로 이어 가세요.",
      ),
  ).toBe(true);
  await wire.become({ tool: "claude" });
  expect(screen.queryByText(/그림 때문이라면/)).toBeNull();
});
test("pictures_are_drawn_from_data", async () => {
  ready();
  const wire = await mountTab(
    { features },
    chatTask("c"),
    timelinePage([row(1, { kind: "user", text: "처음", images: [{ ...image, id: "old" }] })], 1),
  );
  await waitFor(() => expect(wire.requests("agents.attachment")).toHaveLength(2));
  await act(async () => {
    for (const { id, params } of wire.requests("agents.attachment"))
      wire.deliver({
        type: "response",
        id,
        result: { image: { ...image, id: (params as { image: string }).image }, data: "AAAA" },
      });
  });
  pick();
  await waitFor(() => expect(document.querySelectorAll("[data-image] img")).toHaveLength(3));
  for (const img of document.querySelectorAll<HTMLImageElement>("[data-image] img"))
    expect(img.src).toMatch(/^data:image\//);
  expect(document.querySelector('img[src^="blob:"]')).toBeNull();
  await waitFor(() => expect(wire.requests("agents.attach")).toHaveLength(1));
  const piece = wire.request("agents.attach").params as AttachPiece;
  await act(async () => wire.reply("agents.attach", { received: 8, done: { ...image, id: piece.image } }));
  expect(document.querySelectorAll("[data-state=ready] img")).toHaveLength(2);
  expect(wire.requests("agents.attachment")).toHaveLength(2);
  fireEvent.click(document.querySelector("[data-image] img")!);
  expect(screen.getByRole("dialog").querySelector("img")?.src).toMatch(/^data:image\//);
});
test("a mixed paste leaves its text with the editor", async () => {
  const chat = await mount({ state: { features } });
  fireEvent.paste(chat.box(), {
    clipboardData: { files: [file], getData: (type: string) => (type === "text/plain" ? "글" : "") },
  });
  expect(chat.text()).toBe("글");
  await waitFor(() => expect(chat.wire.requests("agents.attach")).toHaveLength(1));
});
test("a_dropped_text_file_asks_first", async () => {
  const wire = await mountTab({ features });
  fireEvent.drop(document.querySelector("[data-chat]")!, {
    dataTransfer: { types: ["Files"], files: [new File(["token"], "C:\\private\\ok.txt")] },
  });
  const insert = await screen.findByText("글로 넣기");
  expect(wire.requests("secrets.mask")).toHaveLength(0);
  fireEvent.click(insert);
  expect(screen.queryByText("그림을 올리는 중입니다")).toBeNull();
  expect(screen.getByText("비밀을 확인하는 중입니다")).toBeInTheDocument();
  await act(async () =>
    wire.deliver({ type: "response", id: wire.request("secrets.mask").id, error: { code: "secrets_locked" } }),
  );
  expect(screen.getByText(/비밀 저장소가 잠겨/)).toBeInTheDocument();
  expect(partsOf("c").quotes).toEqual([]);
  fireEvent.click(insert);
  const { text } = wire.request("secrets.mask", -1).params as { text: string };
  expect(text).not.toContain("private");
  await act(async () => wire.reply("secrets.mask", { text: text.replace("token", "[REDACTED]"), count: 1 }));
  expect(document.querySelector("[data-quote]")).toHaveTextContent("비밀 1곳을 가렸습니다");
  typeText("읽어");
  fireEvent.click(button(/^보내기/));
  await answerMask(wire, 3);
  await waitFor(() => expect(wire.requests("agents.submit")).toHaveLength(1));
  expect(wire.request("agents.submit").params).toMatchObject({
    content: { text: expect.stringMatching(/ok.txt[\s\S]*REDACTED/) },
  });
});
test("a draft does not leave ahead of another window's pending picture", async () => {
  const chat = await mount({ state: { features } });
  chat.type("글");
  localStorage.setItem(
    "devbox.agentParts",
    JSON.stringify({ c: { images: [], pending: [{ id: "other", name: "다른 그림" }], quotes: [] } }),
  );
  chat.press();
  expect(document.querySelector('[data-state="pending"]')).toHaveTextContent("다른 그림: 다 올리지 못했습니다.");
  chat.press();
  expect(chat.wire.requests("agents.submit")).toHaveLength(0);
  fireEvent.click(button(/^빼기.*다른 그림/));
  expect(chat.wire.request("agents.attachment_remove").params).toEqual({ id: "c", image: "other" });
});
test("an arrival after a lost answer clears just the old picture", async () => {
  ready();
  const chat = await mount({ state: { features } });
  chat.type("첫 글");
  chat.press();
  await chat.sent(1);
  await chat.lose();
  const second = { ...image, id: "two" };
  act(() => useParts.getState().change("c", (now) => ({ ...now, images: [...now.images, second] })));
  chat.type("새 글");
  chat.become({
    features,
    queue: {
      items: [
        {
          id: chat.params().requestId,
          version: 1,
          atMs: 1,
          content: chat.params().content,
          reason: null,
          state: "queued",
        },
      ],
      paused: null,
      direct: null,
    },
  });
  expect(partsOf("c").images).toEqual([second]);
  expect(chat.text()).toBe("새 글");
});
test("a reservation returns with all images even when the draft is full", async () => {
  intoDraft("c", "먼저");
  useParts
    .getState()
    .change("c", (now) => ({ ...now, images: Array.from({ length: 8 }, (_, i) => ({ ...image, id: String(i) })) }));
  returning("c", "old", "나중", undefined, ["again"]);
  forgetWindow();
  restore("c", "old");
  const chat = await mount({ state: { features } });
  expect(chat.text()).toContain("나중");
  expect(document.querySelectorAll("[data-image]")).toHaveLength(9);
  chat.press();
  expect(chat.wire.requests("agents.submit")).toHaveLength(0);
});
test("a picture arriving during a composition leaves the syllable alone", async () => {
  const chat = await mount({ state: { features } });
  chat.type("한");
  fireEvent.compositionStart(chat.box());
  composeText("ㄱ");
  act(ready);
  expect(fireEvent.mouseDown(button(/^파일 넣기/))).toBe(false);
  expect(fireEvent.click(button(/^빼기/))).toBe(false);
  expect(partsOf("c").images).toEqual([image]);
  composeText("글", 1);
  fireEvent.compositionEnd(chat.box());
  expect(chat.text()).toBe("한글");
  expect(chat.wire.requests("agents.submit")).toHaveLength(0);
});
