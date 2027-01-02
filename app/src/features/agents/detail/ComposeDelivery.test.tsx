import { QueryClient } from "@tanstack/react-query";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { type ErrorCode, RpcError } from "../../../rpc/client";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { ProjectWire } from "../../projects/test-wire";
import { task } from "../test-fixtures";
import { Compose } from "./Compose";
import { dropDrafts, stampOf, useDrafts, useSending } from "./drafts";

const key = "devbox.agentDrafts";
const id = "cli";
const words = "터미널에서 실행할 지시";
const saved = () => JSON.parse(localStorage.getItem(key)!).state;
const field = () => screen.getByLabelText("에이전트에게 보낼 지시");
const edit = (value: string) => fireEvent.change(field(), { target: { value } });
const submit = () =>
  act(async () => {
    fireEvent.submit(field().closest("form")!);
  });
const button = () => screen.getByRole("button", { name: /^보내기/ });
async function open() {
  const wire = new ProjectWire();
  const show = vi.fn();
  const view = render(
    <RpcProvider client={wire.client}>
      <Compose agentId={id} onShowTerminal={show} />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  return { wire, view, show, requests: () => wire.requests("agents.send") };
}
beforeEach(async () => {
  localStorage.clear();
  useSending.setState({ keys: {} });
  await useDrafts.persist.rehydrate();
});
afterEach(cleanup);

test("a new daemon cannot receive a CLI press that waited for the shared lock", async () => {
  const { wire, requests } = await open();
  edit(words);
  let release!: () => void;
  const held = navigator.locks.request(
    key,
    () =>
      new Promise<void>((done) => {
        release = done;
      }),
  );
  await submit();
  wire.client.daemonId = "restarted";
  await act(async () => {
    release();
    await held;
  });
  expect(requests()).toHaveLength(0);
  expect(saved().cliAttempts?.[id]).toBeUndefined();
  expect(field()).toHaveValue(words);
  expect(button()).toBeEnabled();
});

test.each(["restarted", "expired", "clock reset", "legacy", "wrong receipt", "lost response"])(
  "after reopening a CLI draft, %s refreshes task state without another delivery",
  async (problem) => {
    const first = await open();
    const start = Date.now();
    const now = vi.spyOn(Date, "now").mockReturnValue(start);
    edit(words);
    await submit();
    const stamp = stampOf(id);
    first.view.unmount();
    const record = saved();
    if (problem === "legacy") delete record.cliReceipts;
    if (problem === "wrong receipt")
      record.cliReceipts = { [id]: { requestId: "other", sentAt: start, daemonId: "projects" } };
    localStorage.setItem(key, JSON.stringify({ state: record, version: 0 }));
    await useDrafts.persist.rehydrate();
    const { wire, requests } = await open();
    if (problem === "restarted") wire.client.daemonId = "restarted";
    if (problem === "expired") now.mockReturnValue(start + 600_000);
    if (problem === "clock reset") now.mockReturnValue(start - 1);
    const refresh = vi.spyOn(QueryClient.prototype, "invalidateQueries");
    await act(async () => void fireEvent.click(screen.getByRole("button", { name: "전송 결과 확인" })));
    if (problem === "lost response") {
      expect(requests()).toMatchObject([{ type: "lookup", clientRequestId: stamp }]);
      await act(async () =>
        wire.deliver({ type: "response", id: requests()[0]!.id, error: { code: "result_unknown" } }),
      );
    } else expect(requests()).toHaveLength(0);
    expect(refresh).toHaveBeenCalledWith({ queryKey: ["agents.get", { id }] });
    expect(screen.getByRole("alert")).toHaveTextContent("이전 요청의 결과를 확인하지 못했습니다.");
    expect(button()).toBeDisabled();
    expect(saved().cliAttempts[id]).toBe(stamp);
    expect(field()).toHaveValue(words);
  },
);

test.each(["success", "unknown", "later edit", "refusal"])(
  "checking CLI delivery only looks up the original receipt (%s)",
  async (outcome) => {
    const { wire, requests } = await open();
    edit(words);
    await submit();
    const original = requests()[0]!;
    await act(async () => wire.close());
    await act(async () => wire.connect());
    await submit();
    expect(requests()).toHaveLength(1);
    await act(async () => void fireEvent.click(screen.getByRole("button", { name: "전송 결과 확인" })));
    const lookup = requests()[1]!;
    expect(lookup).toMatchObject({
      type: "lookup",
      clientRequestId: original.clientRequestId,
      params: original.params,
    });
    expect(requests().filter((row) => row.type === "request")).toHaveLength(1);
    if (outcome === "later edit") edit("계속 쓴 새 글");
    const reply =
      outcome === "unknown"
        ? { error: { code: "result_unknown" } }
        : outcome === "refusal"
          ? { error: { code: "agents.bad_state" } }
          : { result: task(id) };
    await act(async () => wire.deliver({ type: "response", id: lookup.id, ...reply }));
    if (outcome === "unknown") {
      expect(button()).toBeDisabled();
      expect(saved().cliAttempts[id]).toBe(original.clientRequestId);
      expect(screen.getByRole("alert")).toHaveTextContent("이전 요청의 결과를 확인하지 못했습니다.");
      expect(field()).toHaveValue(words);
    } else if (outcome === "refusal") {
      expect(button()).toBeEnabled();
      expect(field()).toHaveValue(words);
      expect(stampOf(id)).not.toBe(original.clientRequestId);
    } else {
      expect(field()).toHaveValue(outcome === "later edit" ? "계속 쓴 새 글" : "");
      expect(saved().cliAttempts?.[id]).toBeUndefined();
    }
    expect(requests()).toHaveLength(2);
  },
);

test.each(["request_capacity", "invalid_params", "hello_required"])(
  "a failed lookup does not release the original attempt on %s",
  async (code) => {
    const { wire, requests } = await open();
    edit(words);
    await submit();
    const original = requests()[0]!;
    await act(async () => wire.close());
    await act(async () => wire.connect());
    await act(async () => void fireEvent.click(screen.getByRole("button", { name: "전송 결과 확인" })));
    const lookup = requests()[1]!;
    expect(lookup.type).toBe("lookup");
    await act(async () => wire.deliver({ type: "response", id: lookup.id, error: { code } }));
    expect(saved().cliAttempts[id]).toBe(original.clientRequestId);
    expect(button()).toBeDisabled();
    await submit();
    expect(requests()).toHaveLength(2);
  },
);

test("the saved CLI receipt still blocks replay when only the attempt marker is lost", async () => {
  const first = await open();
  edit(words);
  const original = stampOf(id);
  await submit();
  first.view.unmount();
  const record = saved();
  delete record.cliAttempts;
  localStorage.setItem(key, JSON.stringify({ state: record, version: 0 }));
  await useDrafts.persist.rehydrate();
  const next = await open();
  next.wire.client.daemonId = "new";
  await submit();
  expect(next.requests()).toHaveLength(0);
  expect(saved().cliReceipts[id].requestId).toBe(original);
  expect(button()).toBeDisabled();
});

test("a capacity refusal permits a new press without silently retrying", async () => {
  const { wire, requests } = await open();
  edit(words);
  await submit();
  const original = requests()[0]!;
  await act(async () => wire.deliver({ type: "response", id: original.id, error: { code: "request_capacity" } }));
  expect(screen.getByRole("alert")).toHaveTextContent("새 요청을 실행하지 않았습니다.");
  expect(field()).toHaveValue(words);
  expect(button()).toBeEnabled();
  expect(requests()).toHaveLength(1);
  await submit();
  expect(requests()[1]?.type).toBe("request");
  expect(requests()[1]?.clientRequestId).not.toBe(original.clientRequestId);
});

test("a closed window and a new daemon cannot repeat a CLI request without a new edit", async () => {
  const first = await open();
  edit(words);
  const stamp = stampOf(id);
  await submit();
  expect(first.requests()).toHaveLength(1);
  expect(first.requests()[0]!.clientRequestId).toBe(stamp);
  // No response or storage event makes it back to this window.
  first.view.unmount();
  await useDrafts.persist.rehydrate();
  const next = await open();
  expect(field()).toHaveValue(words);
  await submit();
  expect(next.requests()).toHaveLength(0);
  expect(stampOf(id)).toBe(stamp);
  expect(button()).toBeDisabled();
  expect(screen.getByRole("alert")).toHaveTextContent(/터미널.*직접/);
  fireEvent.click(screen.getByRole("button", { name: "터미널 보기" }));
  expect(next.show).toHaveBeenCalledOnce();
  edit("");
  edit(words);
  expect(button()).toBeEnabled();
  await submit();
  expect(next.requests()).toHaveLength(1);
  expect(next.requests()[0]!.clientRequestId).not.toBe(stamp);
  await act(async () => next.wire.reply("agents.send", task(id)));
  expect(field()).toHaveValue("");
  expect(saved().cliAttempts?.[id]).toBeUndefined();
});

test.each(["internal", "cancelled", "connection_lost", "result_unknown", "timeout"])(
  "%s preserves the original CLI request even after the same form is submitted again",
  async (code) => {
    const { wire } = await open();
    edit(words);
    const stamp = stampOf(id);
    // Inject uncertain outcomes at the RPC boundary.
    const call = vi.spyOn(wire.client, "call").mockRejectedValueOnce(new RpcError(code as ErrorCode));
    await submit();
    await submit();
    expect(call).toHaveBeenCalledOnce();
    expect(field()).toHaveValue(words);
    expect(stampOf(id)).toBe(stamp);
    expect(saved().cliAttempts[id]).toBe(stamp);
    expect(screen.getByRole("alert")).toHaveTextContent(/터미널.*직접/);
  },
);

test("the lock sees the first attempt before its reply or a storage event in the other window", async () => {
  const { requests } = await open();
  edit(words);
  const snapshot = useDrafts.getState();
  const sending = useSending.getState();
  await submit();
  expect(requests()).toHaveLength(1);
  // Restore the state seen by a second window already showing the same version.
  act(() => {
    useDrafts.setState(snapshot);
    useSending.setState(sending);
  });
  await submit();
  expect(requests()).toHaveLength(1);
  expect(screen.getByRole("alert")).toHaveTextContent(/터미널.*직접/);
});

test("ending an IME session without an edit cannot turn an attempted instruction into a new one", async () => {
  const { wire, requests } = await open();
  edit(words);
  const original = stampOf(id);
  await submit();
  await act(async () => wire.fail("agents.send"));
  fireEvent.compositionStart(field());
  fireEvent.compositionEnd(field());
  await submit();
  expect(requests()).toHaveLength(1);
  expect(stampOf(id)).toBe(original);
});

test("cancelling an IME edit after a partial syllable restores the same attempted instruction", async () => {
  const { wire, requests } = await open();
  edit(words);
  const original = stampOf(id);
  await submit();
  await act(async () => wire.fail("agents.send"));
  fireEvent.compositionStart(field());
  fireEvent.input(field(), { target: { value: words + "ㄱ" } });
  expect(saved().text[id]).toBe(words + "ㄱ");
  fireEvent.input(field(), { target: { value: words } });
  fireEvent.compositionEnd(field());
  await submit();
  expect(requests()).toHaveLength(1);
  expect(stampOf(id)).toBe(original);
  expect(saved().cliAttempts[id]).toBe(original);
  fireEvent.compositionStart(field());
  fireEvent.input(field(), { target: { value: words + "ㄱ" } });
  fireEvent.compositionEnd(field(), { target: { value: words + "가" } });
  await submit();
  expect(requests()).toHaveLength(2);
  expect(requests()[1]!.clientRequestId).not.toBe(original);
});

test("a second window learns of a pending send even when its draft text and stamp have not changed", async () => {
  await open();
  edit(words);
  const oldValue = localStorage.getItem(key);
  const record = saved();
  record.cliAttempts = { [id]: stampOf(id) };
  const newValue = JSON.stringify({ state: record, version: 0 });
  localStorage.setItem(key, newValue);
  act(() => {
    window.dispatchEvent(new StorageEvent("storage", { key, oldValue, newValue }));
  });
  expect(button()).toBeDisabled();
  expect(screen.getByRole("alert")).toHaveTextContent(/터미널.*직접/);
});

test("an ignored settlement write leaves the protected draft available for inspection", async () => {
  const { wire, requests } = await open();
  edit(words);
  await submit();
  const original = stampOf(id);
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {});
  await act(async () => wire.reply("agents.send", task(id)));
  expect(field()).toHaveValue(words);
  expect(stampOf(id)).toBe(original);
  expect(button()).toBeDisabled();
  await submit();
  expect(requests()).toHaveLength(1);
});

test("a confirmed rejection, unlike an uncertain result, enables a fresh request for the unchanged draft", async () => {
  const { wire, requests } = await open();
  edit(words);
  await submit();
  const first = requests()[0]!;
  await act(async () => wire.deliver({ type: "response", id: first.id, error: { code: "agents.awaiting_input" } }));
  expect(field()).toHaveValue(words);
  expect(button()).toBeEnabled();
  await submit();
  expect(requests()).toHaveLength(2);
  expect(requests()[1]!.clientRequestId).not.toBe(first.clientRequestId);
});

test.each(["throw", "ignore"])("a storage %s while marking an attempt never invokes the CLI", async (action) => {
  const { requests } = await open();
  edit(words);
  const stamp = stampOf(id);
  const save = Storage.prototype.setItem;
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, name, value) {
    if (name !== key) return save.call(this, name, value);
    if (action === "throw") throw new Error("quota");
  });
  await submit();
  expect(requests()).toHaveLength(0);
  expect(saved().text[id]).toBe(words);
  expect(stampOf(id)).toBe(stamp);
  expect(screen.getByRole("alert")).toHaveTextContent("저장");
});

test("an old unstamped draft gets one durable number and keeps it through unrelated writes", async () => {
  localStorage.setItem(key, JSON.stringify({ state: { text: { [id]: words } }, version: 0 }));
  await useDrafts.persist.rehydrate();
  const { requests, wire } = await open();
  await submit();
  expect(requests()).toHaveLength(1);
  const stamp = requests()[0]!.clientRequestId;
  expect(stamp).toEqual(expect.any(String));
  await act(async () => wire.fail("agents.send"));
  act(() => {
    for (let i = 0; i < 105; i++) useDrafts.getState().set("other" + i, "새 글");
  });
  expect(saved().stamps[id]).toBe(stamp);
  expect(saved().cliAttempts[id]).toBe(stamp);
  await submit();
  expect(requests()).toHaveLength(1);
  act(() => dropDrafts(new Set([id])));
  expect(saved().cliAttempts?.[id]).toBeUndefined();
});

test("the editor's normalized newlines do not make a legacy Windows draft look stale", async () => {
  localStorage.setItem(key, JSON.stringify({ state: { text: { [id]: "첫째\r\n둘째" } }, version: 0 }));
  await useDrafts.persist.rehydrate();
  const { requests } = await open();
  expect(field()).toHaveValue("첫째\n둘째");
  await submit();
  expect(requests()).toHaveLength(1);
  expect(requests()[0]!.params).toEqual({ id, text: "첫째\n둘째" });
});

test("an unreadable attempt marker cannot be mistaken for a never submitted draft", async () => {
  const corrupt = { text: { [id]: words }, stamps: { [id]: "s" }, cliAttempts: { [id]: 1 } };
  localStorage.setItem(key, JSON.stringify({ state: corrupt, version: 0 }));
  await useDrafts.persist.rehydrate();
  const { requests } = await open();
  await submit();
  expect(requests()).toHaveLength(0);
  expect(field()).toHaveValue(words);
  edit("직접 고쳤습니다.");
  await submit();
  expect(requests()).toHaveLength(1);
});

test("a reference in a terminal draft is checked for newly registered secrets at delivery", async () => {
  const { wire, requests } = await open();
  const { formatInstruction } = await import("../context/model");
  const attached = formatInstruction(words, {
    kind: "new",
    sources: [{ kind: "log", target: "test", revision: "unknown", start: 1, end: 1, excerpt: "sample" }],
  });
  edit(attached);
  await submit();
  await waitFor(() => expect(wire.requests("secrets.mask")).toHaveLength(1));
  expect(requests()).toHaveLength(0);
  await act(async () => wire.reply("secrets.mask", { text: "[REDACTED]", count: 1 }));
  expect(await screen.findByRole("alert")).toHaveTextContent("비밀");
  expect(requests()).toHaveLength(0);
  expect(field()).toHaveValue(attached);
  expect(saved().cliAttempts?.[id]).toBeUndefined();
});
