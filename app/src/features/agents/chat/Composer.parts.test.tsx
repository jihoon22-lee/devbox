import { act, cleanup, fireEvent, screen, waitFor } from "@testing-library/react";
import type { AttachPiece } from "../../../rpc/gen/rpc";
import { refuseFileDrops } from "../../../shell/fileDrop";
import { useDrafts, useSending } from "../detail/drafts";
import { chatTask, conversation } from "../test-fixtures";
import { ChatTab } from "./ChatTab";
import { partsOf, useParts } from "./parts/parts";
import { restore } from "./queueReturns";
import { forgetWindow, intoDraft, returning } from "./submission";
import { button, mount, turn } from "./test-composer";
import { fakeLayout } from "./test-layout";
import { mountTab } from "./test-tab";
import { composeText, requestRow, row, sizedList, timelinePage, typeText } from "./testing";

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
  await chat.sent(1);
  expect(chat.params().content).toMatchObject({ text: expect.stringContaining("하나") });
  act(() => add("둘"));
  await chat.answer();
  chat.type("다음");
  chat.press();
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
    expect(drop(document.body)).toBe(false);
    expect(drop(pane.querySelector('[data-card="waiting"] [data-request]')!)).toBe(false);
    expect(drop(pane)).toBe(false);
    await waitFor(() => expect(wire.requests("agents.attach")).toHaveLength(1));
    wire.show(<ChatTab task={chatTask("c", "closed")} />);
    expect(drop(document.querySelector("[data-chat]")!)).toBe(false);
    expect(wire.requests("agents.attach")).toHaveLength(1);
  } finally {
    end();
  }
});
test("a_failed_picture_says_that_it_stays", async () => {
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
  fireEvent.click(button(/^빼기$/));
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
