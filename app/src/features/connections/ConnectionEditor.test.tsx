import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { AgentConnection, SaveConnection } from "../../rpc/gen/rpc";
import { RpcProvider } from "../../rpc/RpcProvider";
import { ProjectWire } from "../projects/test-wire";
import { ConnectionEditor } from "./ConnectionEditor";

const button = (name: string) => screen.getByRole("button", { name });
const field = (name: string) => screen.getByRole("textbox", { name });
const secret = () => screen.getByRole("combobox", { name: "인증에 사용할 비밀 이름" });
const writing = () => screen.getByRole("checkbox", { name: "쓰기 허용" });
const review = () => button("저장 내용 확인");
const save = "연결 저장";
const change = (el: HTMLElement, value: string) => fireEvent.change(el, { target: { value } });
const existing: AgentConnection = {
  id: "267a10bc-4cba-4cea-9235-89af7409be7a",
  version: 7,
  config: {
    protocol: "a2a",
    name: "이전 연결",
    endpoint: "https://demo.invalid/rpc",
    cardUrl: "https://demo.invalid/card",
    write: true,
    secretRef: "SERVICE_KEY",
  },
  info: null,
  checkedMs: null,
  archived: false,
};

async function setup(initial: AgentConnection | null = null) {
  const wire = new ProjectWire();
  const onSave = vi.fn((_input: SaveConnection) => Promise.resolve(true));
  const onClose = vi.fn();
  const editor = (current: AgentConnection | null, disabled = false) => (
    <RpcProvider client={wire.client}>
      <ConnectionEditor current={current} disabled={disabled} onSave={onSave} onClose={onClose} />
    </RpcProvider>
  );
  const { rerender } = render(editor(initial));
  await waitFor(() => expect(wire.requests("secrets.list")).toHaveLength(1));
  await act(async () =>
    wire.reply("secrets.list", [
      { name: "SERVICE_KEY", hasValue: true },
      { name: "MISSING", hasValue: false },
    ]),
  );
  await screen.findByRole("option", { name: /MISSING/ });
  return {
    wire,
    onSave,
    onClose,
    update: (current: AgentConnection | null, disabled = false) => rerender(editor(current, disabled)),
  };
}

test("a new read-only connection requires confirmation of both normalized URLs and sends no probe", async () => {
  const { wire, onSave, onClose } = await setup();
  expect(writing()).not.toBeChecked();
  expect(secret()).toHaveValue("");
  change(field("연결 이름"), "  확인용  ");
  change(field("요청 URL"), "HTTPS://DEMO.invalid:443/rpc");
  fireEvent.keyDown(field("요청 URL"), { key: "Enter" });
  expect(screen.queryByRole("button", { name: save })).toBeNull();
  fireEvent.click(review());
  const summary = within(screen.getByRole("region", { name: "저장할 연결" }));
  expect(summary.getByText("https://demo.invalid/rpc")).toBeVisible();
  expect(summary.getByText("https://demo.invalid/.well-known/agent-card.json")).toBeVisible();
  expect(summary.getByText("읽기 전용")).toBeVisible();
  expect(onSave).not.toHaveBeenCalled();
  fireEvent.click(button(save));
  await waitFor(() => expect(onClose).toHaveBeenCalledOnce());
  expect(onSave).toHaveBeenCalledWith({
    id: expect.stringMatching(/^[\da-f-]{36}$/),
    expect: 0,
    config: {
      name: "확인용",
      protocol: "a2a",
      endpoint: "https://demo.invalid/rpc",
      cardUrl: "https://demo.invalid/.well-known/agent-card.json",
      secretRef: null,
      write: false,
    },
  });
  expect(wire.sent.filter((m) => m.method).map((m) => m.method)).toEqual(["secrets.list"]);
});

test("protocol and target changes do not carry a previous credential or write grant to a new recipient", async () => {
  const { onSave, onClose } = await setup(existing);
  expect(secret()).toHaveValue("SERVICE_KEY");
  expect(writing()).toBeChecked();
  change(screen.getByRole("combobox", { name: "연결 방식" }), "agUi");
  expect(screen.queryByRole("textbox", { name: "에이전트 카드 URL" })).toBeNull();
  expect(secret()).toHaveValue("");
  expect(writing()).not.toBeChecked();
  change(secret(), "SERVICE_KEY");
  fireEvent.click(writing());
  change(field("요청 URL"), "http://127.0.0.1:4123/events");
  expect(secret()).toHaveValue("");
  expect(writing()).not.toBeChecked();
  expect(screen.getByRole("option", { name: /MISSING/ })).toBeDisabled();
  change(secret(), "SERVICE_KEY");
  fireEvent.click(writing());
  fireEvent.click(review());
  const summary = within(screen.getByRole("region", { name: "저장할 연결" }));
  expect(summary.getByText("SERVICE_KEY")).toBeVisible();
  expect(summary.getByText("AG-UI")).toBeVisible();
  expect(summary.queryByText(/demo\.invalid/)).toBeNull();
  fireEvent.click(button(save));
  await waitFor(() => expect(onClose).toHaveBeenCalledOnce());
  expect(onSave).toHaveBeenCalledWith({
    id: existing.id,
    expect: 7,
    config: {
      name: existing.config.name,
      protocol: "agUi",
      endpoint: "http://127.0.0.1:4123/events",
      cardUrl: null,
      secretRef: "SERVICE_KEY",
      write: true,
    },
  });
});

test("an invalid address or a cross-origin card has no save path", async () => {
  const { onSave } = await setup();
  change(field("연결 이름"), "검토");
  for (const bad of [
    "http://demo.invalid/rpc",
    "https://user@demo.invalid/rpc",
    "https://demo.invalid/?key=unused",
    "https://demo.invalid/../rpc",
    "https://demo.invalid/%2f",
    "https://demo.invalid:0/",
  ]) {
    change(field("요청 URL"), bad);
    expect(review()).toBeDisabled();
  }
  change(field("요청 URL"), "https://demo.invalid");
  change(field("에이전트 카드 URL"), "https://elsewhere.invalid/card");
  expect(review()).toBeDisabled();
  change(field("에이전트 카드 URL"), "https://demo.invalid/card");
  expect(review()).toBeEnabled();
  expect(onSave).not.toHaveBeenCalled();
});

test("a disabled editor or a concurrent edit invalidates review without advancing the expected version", async () => {
  const { update, onSave } = await setup(existing);
  change(field("연결 이름"), "입력 보존");
  fireEvent.click(review());
  update(existing, true);
  update(existing);
  expect(screen.queryByRole("button", { name: save })).toBeNull();
  fireEvent.click(review());
  update({ ...existing, version: 8 });
  expect(screen.queryByRole("button", { name: save })).toBeNull();
  expect(review()).toBeDisabled();
  expect(field("연결 이름")).toHaveValue("입력 보존");
  expect(onSave).not.toHaveBeenCalled();
});

test("a newly redacted destination is not editable or visible even at an unchanged version", async () => {
  const { update, onSave, onClose } = await setup(existing);
  fireEvent.click(review());
  update({
    ...existing,
    config: { ...existing.config, endpoint: "", cardUrl: null, secretRef: null, write: false },
  });
  expect(screen.queryByRole("button", { name: save })).toBeNull();
  expect(screen.queryByText(/demo\.invalid/)).toBeNull();
  expect(screen.queryByRole("textbox", { name: "요청 URL" })).toBeNull();
  fireEvent.click(button("편집 취소"));
  expect(onSave).not.toHaveBeenCalled();
  expect(onClose).toHaveBeenCalledOnce();
});

test("a pending save cannot be repeated and failure preserves edits for a fresh review", async () => {
  const { onSave, onClose } = await setup(existing);
  let finish!: (ok: boolean) => void;
  onSave.mockImplementation(
    () =>
      new Promise<boolean>((resolve) => {
        finish = resolve;
      }),
  );
  change(field("연결 이름"), "변경 중");
  fireEvent.click(review());
  const submit = button(save);
  fireEvent.click(submit);
  fireEvent.click(submit);
  expect(onSave).toHaveBeenCalledOnce();
  await act(async () => finish(false));
  expect(field("연결 이름")).toHaveValue("변경 중");
  expect(review()).toBeEnabled();
  expect(onClose).not.toHaveBeenCalled();
  expect(onSave).toHaveBeenCalledOnce();
});
