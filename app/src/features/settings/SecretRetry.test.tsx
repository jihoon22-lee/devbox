import { webcrypto } from "node:crypto";
import type { QueryClient } from "@tanstack/react-query";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { RpcProvider, useRpcSession } from "../../rpc/RpcProvider";
import { ProjectWire } from "../projects/test-wire";
import { SecretsSettings } from "./SecretsSettings";

beforeEach(() => vi.stubGlobal("crypto", webcrypto));
afterEach(() => vi.unstubAllGlobals());
const opened = { locked: false, keyMismatch: false };
const locked = { locked: true, keyMismatch: true };
const names = [
  { name: "ONE", hasValue: true },
  { name: "TWO", hasValue: true },
];
const button = (name: string) => screen.getByRole("button", { name });
const click = (name: string) => fireEvent.click(button(name));
const type = (name: string, value: string) => fireEvent.change(screen.getByLabelText(name), { target: { value } });

async function setup(status = opened) {
  const wire = new ProjectWire();
  let cache!: QueryClient;
  function Fixture() {
    cache = useRpcSession().qc;
    return <SecretsSettings />;
  }
  render(
    <RpcProvider client={wire.client}>
      <Fixture />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("secrets.status")).toHaveLength(1));
  await act(async () => {
    wire.reply("secrets.status", status);
    wire.reply("secrets.list", names);
  });
  await screen.findByText("ONE · 이 PC에 값 있음");
  return { wire, cache };
}

async function unknown(wire: ProjectWire, method: string, index = 1) {
  await waitFor(() => expect(wire.requests(method)).toHaveLength(index));
  const before = wire.requests("secrets.list").length;
  await act(async () =>
    wire.deliver({ type: "response", id: wire.request(method, -1).id, error: { code: "result_unknown" } }),
  );
  await waitFor(() => expect(wire.requests("secrets.list")).toHaveLength(before + 1));
}

test("a cleared value cannot overwrite a secret on another click or Enter after a lost answer", async () => {
  const { wire } = await setup();
  click("ONE 값 입력");
  type("비밀 값", "fixture");
  click("값 저장");
  await waitFor(() => expect(wire.requests("secrets.set")).toHaveLength(1));
  await act(async () =>
    wire.deliver({ type: "response", id: wire.request("secrets.set").id, error: { code: "connection_lost" } }),
  );
  await waitFor(() => expect(button("값 저장")).toBeEnabled());
  click("값 저장");
  const dialog = await screen.findByRole("dialog", { name: "빈 값 저장" });
  expect(dialog).toHaveAccessibleDescription(/ONE.*빈 값/);
  expect(within(dialog).getByRole("button", { name: "취소" })).toHaveFocus();
  click("취소");
  expect(wire.requests("secrets.set")).toHaveLength(1);
  type("비밀 값", "fixture");
  click("값 저장");
  await unknown(wire, "secrets.set", 2);
  expect(wire.request("secrets.set", -1)).toMatchObject({ type: "lookup" });
  await act(async () => {
    wire.reply("secrets.list", names);
    wire.reply("secrets.status", opened);
  });
  fireEvent.submit(screen.getByLabelText("비밀 값").closest("form")!);
  await screen.findByRole("dialog", { name: "빈 값 저장" });
  click("취소");
  expect(wire.requests("secrets.set")).toHaveLength(2);
  click("TWO 값 입력");
  click("값 저장");
  expect(screen.getByRole("dialog")).toHaveAccessibleDescription(/TWO.*빈 값/);
  click("빈 값 저장");
  await waitFor(() => expect(wire.requests("secrets.set")).toHaveLength(3));
  expect(wire.request("secrets.set", -1)).toMatchObject({ type: "request", params: { name: "TWO", value: "" } });
});

test("a deliberate empty value can be saved as a new request only after another confirmation", async () => {
  const { wire } = await setup();
  type("비밀 이름", "EMPTY");
  click("값 저장");
  click("빈 값 저장");
  await unknown(wire, "secrets.set");
  await act(async () => {
    wire.reply("secrets.list", names);
    wire.reply("secrets.status", opened);
  });
  const fresh = await screen.findByRole("button", { name: "새 요청으로 저장" });
  expect(fresh).toBeEnabled();
  fireEvent.click(fresh);
  expect(wire.requests("secrets.set")).toHaveLength(1);
  click("빈 값 저장");
  await waitFor(() => expect(wire.requests("secrets.set")).toHaveLength(2));
  const sent = wire.request("secrets.set", -1);
  expect(sent).toMatchObject({ type: "request", params: { name: "EMPTY", value: "" } });
  expect(sent.clientRequestId).not.toBe(wire.request("secrets.set").clientRequestId);
});

const destructive = [
  { method: "secrets.delete", open: "ONE 삭제", confirm: "삭제", fresh: "ONE 새 요청으로 삭제" },
  { method: "secrets.reset", open: "비밀 다시 입력", confirm: "모든 값 초기화", fresh: "새 요청으로 초기화" },
] as const;
test.each(destructive)("$method needs two fresh reads and separate consent after an unknown result", async (action) => {
  const { wire } = await setup();
  click(action.open);
  click(action.confirm);
  await unknown(wire, action.method);
  expect(screen.queryByRole("dialog")).toBeNull();
  await act(async () => wire.reply("secrets.list", names));
  expect(screen.queryByRole("button", { name: action.fresh })).toBeNull();
  await act(async () => wire.reply("secrets.status", opened));
  const fresh = await screen.findByRole("button", { name: action.fresh });
  fireEvent.click(fresh);
  expect(screen.getByRole("dialog")).toHaveAccessibleDescription(/새 요청/);
  expect(button("취소")).toHaveFocus();
  click("취소");
  expect(wire.requests(action.method)).toHaveLength(1);
  click(action.fresh);
  click(action.confirm);
  await waitFor(() => expect(wire.requests(action.method)).toHaveLength(2));
  const first = wire.request(action.method);
  const next = wire.request(action.method, -1);
  expect(next).toMatchObject({ type: "request", params: first.params });
  expect(next.clientRequestId).not.toBe(first.clientRequestId);
});

test("deleting another item cannot lose the first item's lookup identity or reuse its confirmation", async () => {
  const { wire } = await setup();
  click("ONE 삭제");
  click("삭제");
  await unknown(wire, "secrets.delete");
  await act(async () => {
    wire.reply("secrets.list", names);
    wire.reply("secrets.status", opened);
  });
  await screen.findByRole("button", { name: "ONE 새 요청으로 삭제" });
  expect(screen.queryByRole("button", { name: "TWO 새 요청으로 삭제" })).toBeNull();
  click("TWO 삭제");
  click("삭제");
  await waitFor(() => expect(wire.requests("secrets.delete")).toHaveLength(2));
  expect(wire.request("secrets.delete", -1)).toMatchObject({ type: "request", params: { name: "TWO" } });
  await act(async () => wire.reply("secrets.delete", { rev: "2" }));
  await waitFor(() => expect(wire.requests("secrets.list")).toHaveLength(3));
  await act(async () => {
    wire.reply("secrets.list", [names[0]]);
    wire.reply("secrets.status", opened);
  });
  click("ONE 삭제");
  click("삭제");
  await waitFor(() => expect(wire.requests("secrets.delete")).toHaveLength(3));
  expect(wire.request("secrets.delete", -1)).toMatchObject({
    type: "lookup",
    clientRequestId: wire.request("secrets.delete").clientRequestId,
  });
});

test.each(destructive)("$method cannot use a new confirmation after the target disappears", async (action) => {
  const { wire, cache } = await setup();
  click(action.open);
  click(action.confirm);
  await unknown(wire, action.method);
  await act(async () => {
    wire.reply("secrets.list", names);
    wire.reply("secrets.status", opened);
  });
  fireEvent.click(await screen.findByRole("button", { name: action.fresh }));
  act(() => cache.setQueryData(["secrets.list", {}], []));
  await waitFor(() => expect(button(action.confirm)).toBeDisabled());
  click(action.confirm);
  expect(wire.requests(action.method)).toHaveLength(1);
  click("취소");
  expect(screen.queryByRole("button", { name: action.fresh })).toBeNull();
});

test("a lost recovery may start over only with the same retyped key and a freshly locked key state", async () => {
  const { wire, cache } = await setup(locked);
  click("복구 문자열 입력");
  type("복구 문자열", "OWND-RECV");
  click("키 복구");
  await unknown(wire, "secrets.import_key");
  await act(async () => {
    wire.reply("secrets.list", names);
    wire.reply("secrets.status", locked);
  });
  const fresh = await screen.findByRole("button", { name: "새 요청으로 복구" });
  expect(fresh).toBeDisabled();
  type("복구 문자열", "OTHER-RECV");
  fireEvent.click(fresh);
  await screen.findByText(/요청이 취소되었습니다/);
  expect(screen.getByLabelText("복구 문자열")).toHaveValue("");
  expect(wire.requests("secrets.import_key")).toHaveLength(1);
  type("복구 문자열", "OWND-RECV");
  click("새 요청으로 복구");
  await waitFor(() => expect(wire.requests("secrets.import_key")).toHaveLength(2));
  const sent = wire.request("secrets.import_key", -1);
  expect(sent).toMatchObject({ type: "request", params: { recovery: "OWND-RECV" } });
  expect(sent.clientRequestId).not.toBe(wire.request("secrets.import_key").clientRequestId);
  expect(cache.getMutationCache().getAll()).toHaveLength(0);
  expect(document.body).not.toHaveTextContent("OWND-RECV");
});

type Action = "secrets.reset" | "secrets.delete" | "secrets.set" | "secrets.import_key";
function submit(method: Action) {
  switch (method) {
    case "secrets.reset":
      click("비밀 다시 입력");
      click("모든 값 초기화");
      break;
    case "secrets.delete":
      click("ONE 삭제");
      click("삭제");
      break;
    case "secrets.set":
      click("ONE 값 입력");
      type("비밀 값", "owned-test-value");
      click("값 저장");
      break;
    case "secrets.import_key":
      if (!screen.queryByLabelText("복구 문자열")) click("복구 문자열 입력");
      type("복구 문자열", "OWND-RECV");
      click("키 복구");
      break;
  }
}

async function loseAnswer(wire: ProjectWire, method: Action, hasValue: boolean) {
  submit(method);
  await waitFor(() => expect(wire.requests(method)).toHaveLength(1));
  expect(wire.request(method).type).toBe("request");
  const before = wire.requests("secrets.list").length;
  await act(async () => wire.close());
  await act(async () => wire.connect());
  await waitFor(() => expect(wire.requests("secrets.list").length).toBeGreaterThan(before));
  await act(async () => {
    wire.reply("secrets.list", [{ name: "ONE", hasValue }]);
    wire.reply("secrets.status", opened);
  });
  if (screen.queryByRole("dialog")) click("취소");
  await screen.findByText(`ONE · 이 PC에 값 ${hasValue ? "있음" : "없음"}`);
}

test.each([
  ["secrets.reset", "secrets.set"],
  ["secrets.delete", "secrets.set"],
  ["secrets.set", "secrets.delete"],
  ["secrets.import_key", "secrets.set"],
] as const)(
  "a late %s lookup acknowledges only that request and leaves a newer %s unresolved",
  async (earlier, later) => {
    const { wire } = await setup();
    await loseAnswer(wire, earlier, earlier === "secrets.set" || earlier === "secrets.import_key");
    await loseAnswer(wire, later, true);
    submit(earlier);
    await waitFor(() => expect(wire.requests(earlier)).toHaveLength(2));
    expect(wire.request(earlier, -1)).toMatchObject({
      type: "lookup",
      clientRequestId: wire.request(earlier).clientRequestId,
    });
    const before = wire.requests("secrets.list").length;
    await act(async () => wire.reply(earlier, { rev: "2" }));
    await waitFor(() => expect(wire.requests("secrets.list").length).toBeGreaterThan(before));
    await act(async () => {
      wire.reply("secrets.list", [{ name: "ONE", hasValue: true }]);
      wire.reply("secrets.status", opened);
    });
    expect.soft(screen.queryByText(/이전 요청.*성공.*변경하지 않았습니다/)).toBeInTheDocument();
    submit(later);
    await waitFor(() => expect(wire.requests(later)).toHaveLength(2));
    expect(wire.request(later, -1)).toMatchObject({
      type: "lookup",
      clientRequestId: wire.request(later).clientRequestId,
    });
  },
);
