import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import { ApiWorkspace } from "./ApiWorkspace";
import { ApiBackendProvider, SendFailure } from "./backend";
import { canFreezeApi, canOpenApiFile } from "./editLock";
import { emptyDraft } from "./model/draft";
import { fileFromDraft } from "./model/fileDraft";
import { prepareApiQuit, useQuitGuard } from "./quitGuard";
import { isDirty, useApiTabs } from "./store";
import { FakeBackend } from "./test-backend";

const project = { kind: "project", projectId: "fixture" } as const;
const personal = { kind: "personal" } as const;
const original = "prior.request.json";
const copy = "edited-copy";
const text = JSON.stringify(fileFromDraft(emptyDraft(), "other"));

afterEach(() => {
  cleanup();
  useQuitGuard.getState().request?.answer(false);
  useApiTabs.getState().reset();
  expect(canFreezeApi()).toBe(true);
  expect(canOpenApiFile()).toBe(true);
});

function setup(reviewed = false, mask = false) {
  const backend = new FakeBackend();
  const draft = emptyDraft();
  draft.url = "https://fixture.invalid/";
  if (mask) {
    draft.authKind = "bearer";
    draft.auths.bearer = { token: "fixture" };
  }
  const source = JSON.stringify(fileFromDraft(draft, "prior"));
  const digest = backend.seed(project, original, source);
  useApiTabs.getState().openFile(project, original, source, digest, reviewed);
  const view = render(
    <ApiBackendProvider backend={backend}>
      <ApiWorkspace />
    </ApiBackendProvider>,
  );
  fireEvent.click(screen.getByRole("button", { name: "새 요청으로 저장" }));
  fireEvent.change(screen.getByLabelText("요청 이름"), { target: { value: copy } });
  return { backend, ...view };
}

const click = (title: string | RegExp, button: string) => {
  const dialog = screen.getByRole("dialog", { name: title });
  fireEvent.click(within(dialog).getByRole("button", { name: button }));
};
const saveName = () => click("새 요청으로 저장", "저장");
const review = "검토하고 저장할까요?";
const mask = /직접 입력한 비밀/;

async function mustProtect() {
  const owner = new AbortController();
  try {
    await act(async () => {
      expect(await prepareApiQuit(owner.signal)).toBe(false);
      expect(useQuitGuard.getState().request).toBeUndefined();
    });
  } finally {
    act(() => owner.abort());
  }
  act(() => {
    expect(useApiTabs.getState().openFile(personal, "retry.request.json", text, "retry")).toBeUndefined();
  });
  expect(useApiTabs.getState().tabs.map((tab) => tab.path)).toEqual([original]);
}

function delayedList(backend: FakeBackend) {
  const list = backend.list.getMockImplementation()!;
  let release!: () => void;
  backend.list.mockImplementationOnce(
    (root) =>
      new Promise((resolve) => {
        release = () => resolve(list(root));
      }),
  );
  saveName();
  return release;
}

test.each(["list", "review", "mask", "write"])(
  "the named save stays protected during %s and completes after rollback",
  async (stage) => {
    const { backend } = setup(stage !== "review", stage === "mask");
    let release!: () => void;
    if (stage === "write") {
      const write = backend.write.getMockImplementation()!;
      backend.write.mockImplementationOnce(
        (...args) =>
          new Promise((resolve) => {
            release = () => resolve(write(...args));
          }),
      );
    }
    if (stage === "list") release = delayedList(backend);
    else saveName();
    await act(async () => {});
    try {
      if (stage === "review" || stage === "mask")
        expect(screen.getByRole("dialog", { name: stage === "mask" ? mask : review })).toBeInTheDocument();
      await mustProtect();
      expect(backend.send).not.toHaveBeenCalled();
      expect(backend.setSecret).not.toHaveBeenCalled();
      expect(backend.write).toHaveBeenCalledTimes(stage === "write" ? 1 : 0);
      if (stage === "review") click(review, "검토하고 저장");
      if (stage === "mask") click(mask, "가리고 저장");
    } finally {
      await act(async () => release?.());
    }
    expect(backend.write).toHaveBeenCalledOnce();
    expect(backend.write.mock.calls[0]![1]).toBe(copy + ".request.json");
    expect(backend.send).not.toHaveBeenCalled();
    expect(canFreezeApi()).toBe(true);
    expect(canOpenApiFile()).toBe(true);
  },
);

test.each(["review", "mask"])(
  "cancelling %s releases only the current name without sending or saving it",
  async (stage) => {
    const { backend } = setup(false, true);
    saveName();
    await act(async () => {});
    if (stage === "mask") click(review, "검토하고 저장");
    expect(canFreezeApi()).toBe(false);
    click(stage === "mask" ? mask : review, "취소");
    expect(canFreezeApi()).toBe(true);
    expect(canOpenApiFile()).toBe(true);
    expect(backend.write).not.toHaveBeenCalled();
    expect(backend.send).not.toHaveBeenCalled();
    expect(backend.setSecret).not.toHaveBeenCalled();
  },
);

test("no gap opens between the lookup microtasks and the rendered review prompt", async () => {
  const { backend } = setup();
  const release = delayedList(backend);
  await act(async () => {
    release();
    for (let i = 0; i < 15; i++) {
      await Promise.resolve();
      expect(canFreezeApi()).toBe(false);
      expect(canOpenApiFile()).toBe(false);
    }
  });
  click(review, "취소");
  expect(canFreezeApi()).toBe(true);
});

test("a failed write preserves the name and edits for a successful retry", async () => {
  const { backend } = setup(true);
  backend.write.mockRejectedValueOnce(new Error("owned failure"));
  saveName();
  await act(async () => {});
  expect(screen.queryByLabelText("요청 이름")).toHaveValue(copy);
  await mustProtect();
  saveName();
  await act(async () => {});
  expect(backend.write).toHaveBeenCalledTimes(2);
  expect(backend.write.mock.calls[1]![1]).toBe(copy + ".request.json");
  expect(screen.getByLabelText("URL")).toHaveValue("https://fixture.invalid/");
  expect(canFreezeApi()).toBe(true);
});

test("cancelling the lookup retires the old result without releasing a newer name", async () => {
  const { backend } = setup(true);
  const release = delayedList(backend);
  try {
    click("새 요청으로 저장", "취소");
    expect(canFreezeApi()).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: "새 요청으로 저장" }));
    fireEvent.change(screen.getByLabelText("요청 이름"), { target: { value: "newer" } });
  } finally {
    await act(async () => release());
  }
  expect(backend.write).not.toHaveBeenCalled();
  expect(screen.getByLabelText("요청 이름")).toHaveValue("newer");
  await mustProtect();
  click("새 요청으로 저장", "취소");
  expect(canFreezeApi()).toBe(true);
});

test("an orphaned list reply cannot start a write after its editor is gone", async () => {
  const { backend, unmount } = setup(true);
  const release = delayedList(backend);
  unmount();
  try {
    expect(canFreezeApi()).toBe(true);
  } finally {
    await act(async () => release());
  }
  expect(backend.write).not.toHaveBeenCalled();
});

test("a late cancel on the outgoing name dialog cannot unlock a review in the same task", async () => {
  const { backend } = setup();
  const release = delayedList(backend);
  const cancel = within(screen.getByRole("dialog", { name: "새 요청으로 저장" })).getByRole("button", { name: "취소" });
  await act(async () => {
    release();
    for (let i = 0; i < 15; i++) await Promise.resolve();
    if (cancel.isConnected) fireEvent.click(cancel);
  });
  expect(backend.write).not.toHaveBeenCalled();
  if (screen.queryByRole("dialog", { name: review })) {
    await mustProtect();
    click(review, "취소");
  }
  expect(canFreezeApi()).toBe(true);
});

test.each([false, true])(
  "moving secrets keeps ownership until the save succeeds or the user cancels, failed=%s",
  async (failed) => {
    const { backend } = setup(true, true);
    let release!: () => void;
    backend.setSecret.mockImplementationOnce(
      () =>
        new Promise<void>((resolve, reject) => {
          release = () => (failed ? reject(new Error("owned failed secret")) : resolve());
        }),
    );
    saveName();
    await act(async () => {});
    click(mask, "비밀로 옮기기");
    await act(async () => {});
    try {
      expect(backend.setSecret).toHaveBeenCalledOnce();
      expect(backend.write).not.toHaveBeenCalled();
      await mustProtect();
    } finally {
      await act(async () => release());
    }
    if (failed) {
      expect(screen.getByLabelText("요청 이름")).toHaveValue(copy);
      await mustProtect();
      click("새 요청으로 저장", "취소");
      expect(backend.write).not.toHaveBeenCalled();
    } else {
      expect(backend.write).toHaveBeenCalledOnce();
      expect(backend.write.mock.calls[0]![1]).toBe(copy + ".request.json");
    }
    expect(canFreezeApi()).toBe(true);
    expect(backend.send).not.toHaveBeenCalled();
  },
);

test("an obsolete review cancel cannot release the name in the masking dialog", async () => {
  const { backend } = setup(false, true);
  saveName();
  await act(async () => {});
  const dialog = within(screen.getByRole("dialog", { name: review }));
  const confirm = dialog.getByRole("button", { name: "검토하고 저장" });
  const cancel = dialog.getByRole("button", { name: "취소" });
  act(() => {
    fireEvent.click(confirm);
    if (cancel.isConnected) fireEvent.click(cancel);
  });
  expect(screen.getByRole("dialog", { name: mask })).toBeInTheDocument();
  await mustProtect();
  click(mask, "취소");
  expect(canFreezeApi()).toBe(true);
  expect(backend.write).not.toHaveBeenCalled();
});

test("a stale mask cancel cannot discard a name on a failed write", async () => {
  const { backend } = setup(true, true);
  backend.write.mockRejectedValueOnce(new Error("owned failed write"));
  saveName();
  await act(async () => {});
  const dialog = within(screen.getByRole("dialog", { name: mask }));
  const confirm = dialog.getByRole("button", { name: "가리고 저장" });
  const cancel = dialog.getByRole("button", { name: "취소" });
  await act(async () => {
    fireEvent.click(confirm);
    if (cancel.isConnected) fireEvent.click(cancel);
  });
  expect(screen.queryByLabelText("요청 이름")).toHaveValue(copy);
  await mustProtect();
  click("새 요청으로 저장", "취소");
  expect(canFreezeApi()).toBe(true);
  expect(backend.write).toHaveBeenCalledOnce();
});

test.each(["copy", "overwrite"])(
  "review failure after a successful %s keeps one saved target and requires fresh consent",
  async (mode) => {
    const { backend } = setup(true);
    backend.review.mockRejectedValueOnce(new SendFailure("connection_lost"));
    const path = mode === "copy" ? copy + ".request.json" : original;
    if (mode === "copy") saveName();
    else {
      click("새 요청으로 저장", "취소");
      fireEvent.change(screen.getByLabelText("URL"), { target: { value: "https://updated.invalid/" } });
      fireEvent.click(screen.getByRole("button", { name: "저장" }));
    }
    await act(async () => {});
    if (screen.queryByLabelText("요청 이름")) {
      saveName();
      await act(async () => {});
    }
    expect(backend.files.size).toBe(mode === "copy" ? 2 : 1);
    expect(backend.write).toHaveBeenCalledOnce();
    expect(backend.review).toHaveBeenCalledOnce();
    const digest = backend.review.mock.calls[0]![2];
    const tab = useApiTabs.getState().tabs[0]!;
    expect(tab).toMatchObject({ path, digest, reviewed: false, conflict: false });
    expect(isDirty(tab)).toBe(false);
    expect(screen.getByText(/저장했지만 검토/)).toBeVisible();
    expect(canFreezeApi()).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: "보내기" }));
    click("검토하고 보낼까요?", "취소");
    fireEvent.click(screen.getByRole("button", { name: "저장" }));
    click(review, "취소");
    expect(backend.review).toHaveBeenCalledOnce();
    expect(backend.write).toHaveBeenCalledOnce();
    expect(backend.send).not.toHaveBeenCalled();
    expect(useApiTabs.getState().tabs[0]?.reviewed).toBe(false);
    fireEvent.click(screen.getByRole("button", { name: "저장" }));
    click(review, "검토하고 저장");
    await act(async () => {});
    expect(backend.write).toHaveBeenCalledTimes(2);
    expect(backend.write.mock.calls[1]![1]).toBe(path);
    expect(backend.write.mock.calls[1]![3]).toEqual({ kind: "digest", digest });
    expect(backend.files.size).toBe(mode === "copy" ? 2 : 1);
    expect(backend.review).toHaveBeenCalledTimes(2);
    expect(useApiTabs.getState().tabs[0]?.reviewed).toBe(true);
    expect(screen.queryByText(/저장했지만 검토/)).toBeNull();
    expect(backend.send).not.toHaveBeenCalled();
  },
);

test("the written digest is unreviewed while review waits and later edits remain dirty on failure", async () => {
  const { backend } = setup(true);
  let fail!: () => void;
  backend.review.mockImplementationOnce(
    () =>
      new Promise<void>((_resolve, reject) => {
        fail = () => reject(new Error("owned failure"));
      }),
  );
  const write = backend.write.getMockImplementation()!;
  let release!: () => void;
  backend.write.mockImplementationOnce(
    (...args) =>
      new Promise((resolve) => {
        release = () => resolve(write(...args));
      }),
  );
  saveName();
  await act(async () => {});
  fireEvent.change(screen.getByLabelText("URL"), { target: { value: "https://during-write.invalid/" } });
  await act(async () => release());
  try {
    const digest = backend.review.mock.calls[0]![2];
    expect(useApiTabs.getState().tabs[0]).toMatchObject({ path: copy + ".request.json", digest, reviewed: false });
    expect(canFreezeApi()).toBe(false);
    fireEvent.change(screen.getByLabelText("URL"), { target: { value: "https://during-review.invalid/" } });
  } finally {
    await act(async () => fail());
  }
  const tab = useApiTabs.getState().tabs[0]!;
  expect(tab.draft.url).toBe("https://during-review.invalid/");
  expect(isDirty(tab)).toBe(true);
  expect(JSON.parse(backend.text(project, copy + ".request.json")!).request.url).toBe("https://fixture.invalid/");
  expect(tab.reviewed).toBe(false);
  expect(canFreezeApi()).toBe(true);
  expect(backend.send).not.toHaveBeenCalled();
});

test.each(["resolve", "reject"])(
  "a delayed review %s from an older save cannot change the new file revision",
  async (reply) => {
    const { backend } = setup(true);
    let finish!: () => void;
    backend.review.mockImplementationOnce(
      () =>
        new Promise<void>((resolve, reject) => {
          finish = reply === "resolve" ? resolve : () => reject(new Error("old review"));
        }),
    );
    saveName();
    await act(async () => {});
    const tab = useApiTabs.getState().tabs[0]!;
    act(() => useApiTabs.getState().reload(tab.id, { text, digest: "successor", reviewed: false }));
    await act(async () => finish());
    expect(useApiTabs.getState().tabs[0]).toMatchObject({ digest: "successor", reviewed: false, notice: undefined });
    expect(screen.queryByLabelText("요청 이름")).toBeNull();
    expect(canFreezeApi()).toBe(true);
    expect(backend.send).not.toHaveBeenCalled();
  },
);
