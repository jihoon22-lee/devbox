import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import { useDrafts, useSending } from "../detail/drafts";
import { conversation } from "../test-fixtures";
import { useParts } from "./parts/parts";
import { forgetWindow } from "./submission";
import { button, row as instruction, mount, turn } from "./test-composer";
import { mountTab } from "./test-tab";
import { pressKey, row, sizedList, timelinePage, typeText } from "./testing";

const features = { ...conversation("c").features, images: true };
const image = { id: "one", name: "one.png", size: 8, mime: "image/png" };
beforeEach(() => {
  localStorage.clear();
  forgetWindow();
  useDrafts.setState({ text: {}, marks: {}, revisions: {} });
  useSending.setState({ keys: {} });
  useParts.setState({ parts: {} });
  useParts.getState().change("c", (now) => ({ ...now, images: [image] }));
  sizedList({ width: 800, height: 700, row: 100 });
});

test.each(["queue", "timeline", "stop"])("a peer settles the retry before local confirmation (%s)", async (via) => {
  useParts.getState().change("c", (now) => ({ ...now, images: [] }));
  const chat = await mount();
  chat.type("보낼 글");
  chat.press();
  await chat.sent(1);
  const { requestId } = chat.params();
  await chat.refuse("result_unknown");
  if (via === "stop") {
    chat.show({ state: { turn } });
    fireEvent.click(button(/^중단하고 보내기/));
    await waitFor(() => expect(chat.wire.requests("agents.interrupt")).toHaveLength(1));
    await act(async () => chat.wire.reply("agents.interrupt", {}));
    chat.show({});
  } else chat.press();
  await chat.sent(2);
  expect(chat.params().requestId).toBe(requestId);
  await chat.refuse("request_capacity");
  expect(screen.getByRole("alert")).toHaveTextContent("결과 확인 필요");

  // The peer either sees the edit before reading the queue, or gets its answer during the edit.
  if (via !== "timeline") chat.type("새 초안");
  vi.resetModules();
  const peer = await import("./submission");
  if (via !== "timeline") {
    expect(peer.known("c", [requestId])).toHaveLength(1);
  } else {
    await peer.post({ id: "c", missed: vi.fn() }, peer.outgoing("c"), "send", async (request) => {
      expect(request.requestId).toBe(requestId);
      chat.type("새 초안");
      return instruction(requestId, { state: "accepted" });
    });
  }
  expect(peer.outAs("c", "보낼 글")).toBeUndefined();
  chat.show({ state: { queue: { paused: null, direct: null, items: [instruction("unrelated")] } } });
  expect(screen.getByRole("alert")).toHaveTextContent("결과 확인 필요");
  if (via === "timeline") await chat.read([row(1, { kind: "user", instruction: requestId, text: "보낼 글" })]);
  else chat.show({ state: { queue: { paused: null, direct: null, items: [instruction(requestId)] } } });
  await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
  expect(chat.text()).toBe("새 초안");
  expect(chat.wire.requests("agents.submit")).toHaveLength(2);
});

const unsure = "앞에 보낸 지시가 닿았는지 확인하지 못했습니다. 다시 보내면 그림이나 인용이 두 번 갈 수 있습니다.";
test.each(["button", "keyboard"])("warn before a changed resend during the history read: %s", async (via) => {
  const wire = await mountTab({ features });
  typeText("처음");
  fireEvent.click(button(/^보내기/));
  await waitFor(() => expect(wire.requests("agents.submit")).toHaveLength(1));
  const { requestId } = wire.request("agents.submit").params as { requestId: string };
  await act(async () => wire.close());
  typeText(" 변경");
  await act(async () => wire.connect());
  await waitFor(() => expect(wire.requests("agents.conversation").length).toBeGreaterThan(1));
  await act(async () => wire.reply("agents.conversation", conversation("c", { features })));
  await waitFor(() => expect(wire.requests("agents.timeline").length).toBeGreaterThan(1));
  expect(screen.getByText(unsure)).toBeVisible();
  expect(button(/^보내기/)).toBeEnabled();
  if (via === "keyboard") pressKey({ key: "Enter", ctrlKey: true });
  else fireEvent.click(button(/^보내기/));
  await waitFor(() => expect(wire.requests("agents.submit")).toHaveLength(2));
  expect(wire.request("agents.submit", 1).params).not.toMatchObject({ requestId });
  await act(async () =>
    wire.reply("agents.timeline", timelinePage([row(2, { kind: "user", instruction: requestId, text: "처음" })], 2)),
  );
  const retry = wire.request("agents.submit", 1).params as { requestId: string };
  await act(async () => wire.reply("agents.submit", instruction(retry.requestId)));
  expect(screen.queryByText(unsure)).toBeNull();
});

test("a failed resend explains storage beside the unanswered instruction", async () => {
  const chat = await mount({ state: { features } });
  chat.type("처음");
  chat.press();
  await chat.sent(1);
  await chat.lose();
  chat.type("다음");
  const original = Storage.prototype.setItem;
  const writes = vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, key, value) {
    if (key === "devbox.chatSubmits") throw new Error("quota");
    original.call(this, key, value);
  });
  try {
    chat.press();
    await act(async () => {});
    expect(chat.wire.requests("agents.submit")).toHaveLength(1);
    expect(screen.getByText(/보낼 지시를 저장하지 못했습니다/)).toBeVisible();
    expect(screen.getByText(unsure)).toBeVisible();
  } finally {
    writes.mockRestore();
  }
});
