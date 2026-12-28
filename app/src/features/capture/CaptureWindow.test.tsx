import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { RpcError } from "../../rpc/client";
import { RpcProvider } from "../../rpc/RpcProvider";
import { NotesWire } from "../notes/test-wire";
import { CaptureWindow } from "./CaptureWindow";
import { DRAFT_KEY, hideCapture } from "./capture";

vi.mock("./capture", async (original) => ({
  ...(await original<typeof import("./capture")>()),
  hideCapture: vi.fn(async () => {}),
}));
beforeEach(() => {
  sessionStorage.clear();
  vi.mocked(hideCapture).mockClear();
});
afterEach(cleanup);

test("the window restores the draft its session kept across a reload", async () => {
  sessionStorage.setItem(DRAFT_KEY, "kept draft");
  render(
    <RpcProvider client={new NotesWire().client}>
      <CaptureWindow />
    </RpcProvider>,
  );
  expect(screen.getByRole("textbox", { name: "캡처할 내용" })).toHaveValue("kept draft");
  await waitFor(() => expect(screen.getByRole("button", { name: "저장" })).toBeEnabled());
});

test("IME and Shift+Enter do not send, Esc hides while preserving the draft", async () => {
  const wire = new NotesWire();
  render(
    <RpcProvider client={wire.client}>
      <CaptureWindow />
    </RpcProvider>,
  );
  const box = screen.getByRole("textbox", { name: "캡처할 내용" });
  fireEvent.change(box, { target: { value: "한글 draft" } });
  await waitFor(() => expect(screen.getByRole("button", { name: "저장" })).toBeEnabled());
  fireEvent.keyDown(box, { key: "Enter", isComposing: true });
  fireEvent.keyDown(box, { key: "Enter", keyCode: 229 });
  fireEvent.keyDown(box, { key: "Enter", shiftKey: true });
  expect(wire.requests("notes.append")).toHaveLength(0);
  fireEvent.keyDown(box, { key: "Escape" });
  expect(sessionStorage.getItem(DRAFT_KEY)).toBe("한글 draft");
  expect(hideCapture).toHaveBeenCalledTimes(1);
});
test("pending Enter is deduplicated and successful capture clears draft before hiding", async () => {
  const wire = new NotesWire();
  let finish!: (value: unknown) => void;
  wire.handlers["notes.append"] = () =>
    new Promise((r) => {
      finish = r;
    });
  render(
    <RpcProvider client={wire.client}>
      <CaptureWindow />
    </RpcProvider>,
  );
  const box = screen.getByRole("textbox", { name: "캡처할 내용" });
  fireEvent.change(box, { target: { value: "owned capture" } });
  await waitFor(() => expect(screen.getByRole("button", { name: "저장" })).toBeEnabled());
  fireEvent.keyDown(box, { key: "Enter" });
  fireEvent.keyDown(box, { key: "Enter" });
  await waitFor(() => expect(wire.requests("notes.append")).toHaveLength(1));
  expect(hideCapture).not.toHaveBeenCalled();
  await act(async () => finish({ path: "inbox.md", rev: {} }));
  expect(hideCapture).toHaveBeenCalledTimes(1);
  expect(sessionStorage.getItem(DRAFT_KEY)).toBeNull();
  expect(box).toHaveValue("");
});
test.each(["", "\n"])("returning to an uncertain capture after editing keeps it on hold (%j)", async (ending) => {
  const wire = new NotesWire();
  wire.handlers["notes.append"] = () => {
    throw new RpcError("notes.open_unsaved");
  };
  wire.handlers["notes.capture_status"] = () => ({ path: "inbox.md", similar: true });
  sessionStorage.setItem(DRAFT_KEY, "수집");
  render(
    <RpcProvider client={wire.client}>
      <CaptureWindow />
    </RpcProvider>,
  );
  await waitFor(() => expect(screen.getByRole("button", { name: "저장" })).toBeEnabled());
  const box = screen.getByRole("textbox");
  const save = () =>
    act(async () => {
      fireEvent.keyDown(box, { key: "Enter" });
    });
  await save();
  expect(screen.getByRole("button", { name: "새로 저장 준비" })).toBeEnabled();
  fireEvent.change(box, { target: { value: "수집 중" } });
  expect(screen.getByRole("button", { name: "저장" })).toBeEnabled();
  fireEvent.change(box, { target: { value: "수집" + ending } });
  expect(screen.queryByRole("button", { name: "새로 저장 준비" })).toBeNull();
  await save();
  expect(wire.requests("notes.append")).toHaveLength(1);
  expect(wire.requests("notes.capture_status")).toHaveLength(2);
});

test.each([
  "reload",
  "edit then reload",
  "other rejected",
  "other pending",
  "reconnect after choice",
  "reload after choice",
])("a different capture or connection cannot release a pending entry (%s)", async (mode) => {
  const wire = new NotesWire();
  wire.handlers["notes.append"] = ({ text }) => {
    throw new RpcError(text === "A" || mode === "other pending" ? "notes.open_unsaved" : "notes.busy");
  };
  wire.handlers["notes.capture_status"] = () => ({ path: "inbox.md", similar: true });
  sessionStorage.setItem(DRAFT_KEY, "A");
  const view = () =>
    render(
      <RpcProvider client={wire.client}>
        <CaptureWindow />
      </RpcProvider>,
    );
  const first = view();
  const edit = (value: string) => fireEvent.change(screen.getByRole("textbox"), { target: { value } });
  const enter = () =>
    act(async () => {
      fireEvent.keyDown(screen.getByRole("textbox"), { key: "Enter" });
    });
  await waitFor(() => expect(screen.getByRole("button", { name: "저장" })).toBeEnabled());
  await enter();
  if (mode.endsWith("after choice")) fireEvent.click(screen.getByRole("button", { name: "새로 저장 준비" }));
  if (mode.startsWith("other") || mode === "edit then reload") edit("B");
  if (mode.startsWith("other")) await enter();
  if (mode.includes("reload")) {
    first.unmount();
    view();
    await waitFor(() => expect(wire.client.state).toBe("ready"));
  } else if (mode === "reconnect after choice") {
    await act(async () => {
      wire.close();
      wire.connect();
    });
  }
  edit("A");
  await enter();
  expect(wire.requests("notes.append").filter((r) => r.text === "A")).toHaveLength(1);
  expect(wire.requests("notes.capture_status")).toHaveLength(mode === "other pending" ? 3 : 2);
  expect(screen.getByRole("button", { name: "새로 저장 준비" })).toBeEnabled();
});

test("a refused lookup of a separately requested save cannot resolve the earlier capture", async () => {
  const wire = new NotesWire();
  sessionStorage.setItem(DRAFT_KEY, "글");
  wire.handlers["notes.capture_status"] = () => ({ path: "inbox.md", similar: true });
  wire.handlers["notes.append"] = () => {
    switch (wire.requests("notes.append").length) {
      case 1:
        throw new RpcError("notes.open_unsaved");
      case 2:
        wire.close();
        return {};
      default:
        throw new RpcError("notes.busy");
    }
  };
  render(
    <RpcProvider client={wire.client}>
      <CaptureWindow />
    </RpcProvider>,
  );
  await waitFor(() => expect(screen.getByRole("button", { name: "저장" })).toBeEnabled());
  const enter = () =>
    act(async () => {
      fireEvent.keyDown(screen.getByRole("textbox"), { key: "Enter" });
    });
  await enter();
  fireEvent.click(screen.getByRole("button", { name: "새로 저장 준비" }));
  await enter();
  await act(async () => wire.connect());
  await enter();
  await enter();
  expect(wire.sent.filter((r) => r.method === "notes.append")).toMatchObject([
    { type: "request" },
    { type: "request" },
    { type: "lookup" },
  ]);
  expect(wire.requests("notes.capture_status")).toHaveLength(2);
  expect(screen.getByRole("button", { name: "새로 저장 준비" })).toBeEnabled();
});

test("a stalled inbox read cannot block closing, or enable saving with a late answer", async () => {
  const wire = new NotesWire();
  wire.handlers["notes.append"] = () => {
    throw new RpcError("result_unknown");
  };
  let complete!: (answer: unknown) => void;
  wire.handlers["notes.capture_status"] = () =>
    new Promise((resolve) => {
      complete = resolve;
    });
  sessionStorage.setItem(DRAFT_KEY, "saved?");
  render(
    <RpcProvider client={wire.client}>
      <CaptureWindow />
    </RpcProvider>,
  );
  await waitFor(() => expect(screen.getByRole("button", { name: "저장" })).toBeEnabled());
  vi.useFakeTimers();
  try {
    await act(async () => {
      fireEvent.keyDown(screen.getByRole("textbox"), { key: "Enter" });
    });
    expect(wire.requests("notes.capture_status")).toHaveLength(1);
    await act(async () => vi.advanceTimersByTimeAsync(5001).then(() => {}));
    expect(screen.getByRole("button", { name: "받은 글 노트 확인" })).toBeEnabled();
    await act(async () => complete({ path: "inbox.md", similar: true }));
    expect(screen.queryByRole("button", { name: "새로 저장 준비" })).toBeNull();
    fireEvent.keyDown(screen.getByRole("textbox"), { key: "Escape" });
    expect(hideCapture).toHaveBeenCalledOnce();
    expect(sessionStorage.getItem(DRAFT_KEY)).toBe("saved?");
  } finally {
    vi.useRealTimers();
  }
});

test("failed capture stays visible with its draft and an error", async () => {
  const wire = new NotesWire();
  wire.handlers["notes.append"] = () => {
    throw new RpcError("notes.target_unsaved");
  };
  sessionStorage.setItem(DRAFT_KEY, "keep draft");
  render(
    <RpcProvider client={wire.client}>
      <CaptureWindow />
    </RpcProvider>,
  );
  await waitFor(() => expect(screen.getByRole("button", { name: "저장" })).toBeEnabled());
  fireEvent.keyDown(screen.getByRole("textbox", { name: "캡처할 내용" }), { key: "Enter" });
  expect(await screen.findByRole("alert")).toHaveTextContent(/./);
  expect(hideCapture).not.toHaveBeenCalled();
  expect(sessionStorage.getItem(DRAFT_KEY)).toBe("keep draft");
});

test.each(["matching text", "missing text", "unavailable", "reconnect"])(
  "an unknown capture checks the current inbox before a fresh save (%s)",
  async (outcome) => {
    const wire = new NotesWire();
    wire.handlers["notes.append"] = () => {
      throw new RpcError("result_unknown");
    };
    wire.handlers["notes.capture_status"] = () => {
      if (outcome === "unavailable") throw new RpcError("notes.busy");
      return { path: "내 폴더/수집.md", similar: outcome === "matching text" };
    };
    sessionStorage.setItem(DRAFT_KEY, "다시 쓴 내용");
    render(
      <RpcProvider client={wire.client}>
        <CaptureWindow />
      </RpcProvider>,
    );
    const box = screen.getByRole("textbox", { name: "캡처할 내용" });
    await waitFor(() => expect(screen.getByRole("button", { name: "저장" })).toBeEnabled());
    await act(async () => {
      fireEvent.keyDown(box, { key: "Enter" });
    });
    expect(wire.requests("notes.capture_status")).toEqual([{ text: "다시 쓴 내용" }]);
    const arm = () => screen.queryByRole("button", { name: "새로 저장 준비" });
    if (outcome === "unavailable") {
      expect(arm()).toBeNull();
      expect(await screen.findByRole("alert")).toHaveTextContent("받은 글 노트를 읽지 못했습니다");
      expect(sessionStorage.getItem(DRAFT_KEY)).toBe("다시 쓴 내용");
      return;
    }
    expect(screen.getByRole("alert")).toHaveTextContent("내 폴더/수집.md");
    if (outcome === "matching text") expect(screen.getByRole("alert")).toHaveTextContent("비슷한 내용이 있습니다");
    expect(arm()).toBeEnabled();
    if (outcome === "reconnect") {
      await act(async () => {
        wire.close();
        wire.connect();
      });
      expect(arm()).toBeNull();
      expect(box).toHaveValue("다시 쓴 내용");
      return;
    }
    const first = wire.sent.find((r) => r.method === "notes.append");
    fireEvent.click(arm()!);
    expect(wire.requests("notes.append")).toHaveLength(1);
    expect(hideCapture).not.toHaveBeenCalled();
    expect(box).toHaveValue("다시 쓴 내용");
    wire.handlers["notes.append"] = () => ({ path: "내 폴더/수집.md", rev: {} });
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "저장" }));
    });
    const second = wire.sent.filter((r) => r.method === "notes.append")[1]!;
    expect(second).toMatchObject({ type: "request", clientRequestId: expect.any(String) });
    expect(second).not.toMatchObject({ clientRequestId: Reflect.get(first!, "clientRequestId") });
    expect(hideCapture).toHaveBeenCalledOnce();
    expect(box).toHaveValue("");
  },
);

test.each(["cancelled", "request_capacity", "notes.open_unsaved", "internal"])(
  "a %s result cannot silently reissue an append even after the capture reloads",
  async (code) => {
    const wire = new NotesWire();
    const lost = code === "cancelled" || code === "request_capacity";
    wire.handlers["notes.append"] = () => {
      if (lost && wire.requests("notes.append").length === 1) {
        wire.close();
        return {};
      }
      throw new RpcError(code as "cancelled" | "request_capacity" | "notes.open_unsaved" | "internal");
    };
    wire.handlers["notes.capture_status"] = () => ({ path: "inbox.md", similar: true });
    sessionStorage.setItem(DRAFT_KEY, "한 번");
    const mount = () =>
      render(
        <RpcProvider client={wire.client}>
          <CaptureWindow />
        </RpcProvider>,
      );
    const view = mount();
    const enter = () =>
      act(async () => {
        fireEvent.keyDown(screen.getByRole("textbox"), { key: "Enter" });
      });
    await waitFor(() => expect(screen.getByRole("button", { name: "저장" })).toBeEnabled());
    await enter();
    if (lost) {
      await act(async () => wire.connect());
      await enter();
      expect(wire.sent.filter((r) => r.method === "notes.append")[1]).toMatchObject({ type: "lookup" });
    }
    await enter();
    expect(wire.sent.filter((r) => "type" in r && r.type === "request" && r.method === "notes.append")).toHaveLength(1);
    expect(wire.requests("notes.capture_status")).toHaveLength(2);
    view.unmount();
    mount();
    await waitFor(() => expect(screen.getByRole("button", { name: "받은 글 노트 확인" })).toBeEnabled());
    await enter();
    expect(screen.getByRole("alert")).toHaveTextContent("비슷한 내용이 있습니다");
    expect(wire.requests("notes.capture_status")).toHaveLength(3);
    expect(wire.requests("notes.append")).toHaveLength(lost ? 2 : 1);
    expect(sessionStorage.getItem(DRAFT_KEY)).toBe("한 번");
  },
);

test("a capture refused because notes are off says how to turn them back on, since this window has no banner", async () => {
  const wire = new NotesWire();
  wire.handlers["notes.append"] = () => {
    throw new RpcError("notes.disabled");
  };
  sessionStorage.setItem(DRAFT_KEY, "keep draft");
  render(
    <RpcProvider client={wire.client}>
      <CaptureWindow />
    </RpcProvider>,
  );
  await waitFor(() => expect(screen.getByRole("button", { name: "저장" })).toBeEnabled());
  fireEvent.keyDown(screen.getByRole("textbox", { name: "캡처할 내용" }), { key: "Enter" });
  const alert = await screen.findByRole("alert");
  expect(alert).toHaveTextContent("노트 설정을 읽지 못해 노트를 껐습니다.");
  expect(alert).toHaveTextContent("설정 → 앱 진단 → [다시 설정]을 눌러 주세요.");
  expect(hideCapture).not.toHaveBeenCalled();
  expect(sessionStorage.getItem(DRAFT_KEY)).toBe("keep draft");
});

test("Esc keeps unsaved contents visible when sessionStorage cannot preserve the draft", async () => {
  const wire = new NotesWire();
  render(
    <RpcProvider client={wire.client}>
      <CaptureWindow />
    </RpcProvider>,
  );
  const box = screen.getByRole("textbox", { name: "캡처할 내용" });
  fireEvent.change(box, { target: { value: "unsaved owned draft" } });
  const failed = vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw new Error("quota");
  });
  try {
    fireEvent.keyDown(box, { key: "Escape" });
    expect(await screen.findByRole("alert")).toHaveTextContent("임시 내용을 보관하지 못했습니다");
    expect(hideCapture).not.toHaveBeenCalled();
    expect(box).toHaveValue("unsaved owned draft");
  } finally {
    failed.mockRestore();
  }
});
