import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import { createQuitPreparation } from "../../../shell/quitPreparation";
import { ApiWorkspace } from "./ApiWorkspace";
import { ApiBackendProvider, SendFailure } from "./backend";
import { CollectionTree } from "./CollectionTree";
import { dirtyEnvDraftCount, EnvEditor, resetEnvDrafts } from "./EnvEditor";
import { canFreezeApi } from "./editLock";
import { emptyDraft } from "./model/draft";
import { fileFromDraft } from "./model/fileDraft";
import { prepareApiQuit, useQuitGuard } from "./quitGuard";
import { failedWrite } from "./saveOutcome";
import { isDirty, useApiTabs } from "./store";
import { FakeBackend } from "./test-backend";
import { bumpCollections } from "./useCollections";

const personal = { kind: "personal" } as const;
const project = { kind: "project", projectId: "fixture" } as const;
const original = "https://original.invalid/";
const updated = "https://updated.invalid/";
const change = (label: string, value: string) => fireEvent.change(screen.getByLabelText(label), { target: { value } });
const click = (name: string) => fireEvent.click(screen.getByRole("button", { name }));
const confirm = (name: string) => fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name }));
const uncertain = /저장 결과를 확인하지 못했습니다/;
const currentTab = () => useApiTabs.getState().tabs[0]!;

afterEach(() => {
  cleanup();
  useQuitGuard.getState().request?.answer(false);
  resetEnvDrafts();
  useApiTabs.getState().reset();
  expect(canFreezeApi()).toBe(true);
});

async function quit(discard = false) {
  const acks: boolean[] = [];
  const prep = createQuitPreparation(
    { prepareWindowClose: async () => true, cancelWindowClose() {} },
    async (_round, safe) => acks.push(safe),
    () => {},
    prepareApiQuit,
  );
  await act(async () => {
    const preparing = prep.prepare(1);
    useQuitGuard.getState().request?.answer(discard);
    await preparing;
    prep.cancel(1);
  });
  return acks;
}

type Result = "lost" | "offline" | "rejected" | "success";
function delaySave(backend: FakeBackend, result: Result) {
  let release!: () => void;
  const wait = new Promise<void>((resolve) => {
    release = resolve;
  });
  const send = backend.write.getMockImplementation()!;
  backend.write.mockImplementationOnce(async (...args) => {
    const written = result === "lost" || result === "success" ? await send(...args) : undefined;
    await wait;
    if (result === "success") return written!;
    throw new SendFailure(result === "rejected" ? "api.collection_conflict" : "connection_lost");
  });
  return () => act(async () => release());
}

async function overwrite(env: boolean, result: Result) {
  const backend = new FakeBackend();
  const path = env ? "env/stage.json" : "stage.request.json";
  const text = JSON.stringify(
    env
      ? { version: 1, name: "stage", variables: [{ name: "url", value: original }] }
      : fileFromDraft({ ...emptyDraft(), url: original }, "stage"),
  );
  const digest = backend.seed(personal, path, text);
  if (!env) useApiTabs.getState().openFile(personal, path, text, digest);
  const view = (
    <ApiBackendProvider backend={backend}>{env ? <EnvEditor root={personal} /> : <ApiWorkspace />}</ApiBackendProvider>
  );
  const { unmount } = render(view);
  if (env) {
    await screen.findByRole("option", { name: "stage" });
    await act(async () => {
      change("환경", path);
    });
  }
  const field = env ? "변수 1 값" : "URL";
  const save = env ? "환경 저장" : "저장";
  const finish = delaySave(backend, result);
  change(field, updated);
  click(save);
  expect(backend.write).toHaveBeenCalledOnce();
  expect(canFreezeApi()).toBe(false);
  change(field, original);
  return { backend, path, field, save, finish, view, unmount };
}

for (const kind of ["request", "environment"]) {
  const env = kind === "environment";
  const dirty = () => (env ? dirtyEnvDraftCount() === 1 : isDirty(currentTab()));
  const leave = () => click(env ? "새 환경" : "stage 닫기");
  const discard = env ? "변경 버리기" : "변경 버리고 닫기";
  test.each(["lost", "offline", "success", "rejected"] as const)(
    `${kind} reverted while saving requires exit consent unless the write was rejected (%s)`,
    async (result) => {
      const { backend, path, field, finish } = await overwrite(env, result);
      await finish();
      expect(backend.text(personal, path)).toContain(result === "lost" || result === "success" ? updated : original);
      expect(screen.getByLabelText(field)).toHaveValue(original);
      expect(await quit()).toEqual([result === "rejected"]);
      expect(dirty()).toBe(result !== "rejected");
      if (result === "lost" || result === "offline") {
        expect(screen.getByText(uncertain)).toBeVisible();
        expect(await quit(true)).toEqual([true]);
        expect(dirty()).toBe(true);
      }
      expect(backend.write).toHaveBeenCalledOnce();
    },
  );

  test.each(["saving", "lost"])(`${kind} tab close or replacement asks before discard (%s)`, async (phase) => {
    const { field, finish } = await overwrite(env, "lost");
    if (phase === "lost") await finish();
    try {
      leave();
      expect(screen.queryByRole("dialog")).toBeInTheDocument();
      confirm("취소");
    } finally {
      if (phase === "saving") await finish();
    }
    expect(screen.getByLabelText(field)).toHaveValue(original);
    leave();
    confirm(discard);
    expect(screen.queryByLabelText(field)).toBeNull();
    expect(await quit()).toEqual([true]);
  });

  test(`${kind} keeps an uncertain save across remount, then accepts an explicit successful retry`, async () => {
    const { backend, field, save, finish, view, unmount } = await overwrite(env, "offline");
    unmount();
    await finish();
    expect(await quit()).toEqual([false]);
    render(view);
    await act(async () => {});
    change(field, updated);
    change(field, original);
    expect(screen.getByText(uncertain)).toBeVisible();
    expect(backend.write).toHaveBeenCalledOnce();
    await act(async () => {
      click(save);
    });
    expect(backend.write).toHaveBeenCalledTimes(2);
    expect(screen.queryByText(uncertain)).toBeNull();
    expect(await quit()).toEqual([true]);
  });

  test(`${kind} explicit reload of an uncertain overwrite asks before discarding the current draft`, async () => {
    const { backend, field, finish } = await overwrite(env, "lost");
    await finish();
    click("다시 읽기");
    confirm("취소");
    expect(screen.getByLabelText(field)).toHaveValue(original);
    expect(dirty()).toBe(true);
    click("다시 읽기");
    await act(async () => {
      confirm(env ? "변경 버리기" : "다시 읽기");
    });
    expect(screen.getByLabelText(field)).toHaveValue(updated);
    expect(backend.write).toHaveBeenCalledOnce();
    expect(await quit()).toEqual([true]);
  });

  test.each(["reload", "leave"])(`${kind} stale %s consent never discards later edits`, async (operation) => {
    const { field, finish } = await overwrite(env, "lost");
    await finish();
    if (operation === "reload") click("다시 읽기");
    else leave();
    change(field, original + "later");
    await act(async () => {
      confirm(operation === "reload" && !env ? "다시 읽기" : discard);
    });
    expect(screen.queryByLabelText(field)).toHaveValue(original + "later");
    expect(await quit()).toEqual([false]);
  });

  test(`${kind} a rejected retry cannot resolve a missing earlier reply`, async () => {
    const { backend, save, finish } = await overwrite(env, "lost");
    await finish();
    await act(async () => {
      click(save);
    });
    expect(backend.write).toHaveBeenCalledTimes(2);
    expect(backend.write.mock.calls[1]![3]).toEqual(backend.write.mock.calls[0]![3]);
    expect(await quit()).toEqual([false]);
    expect(screen.getByText(uncertain)).toBeVisible();
  });

  test(`${kind} a lost reply after explicit discard cannot mark a successor dirty`, async () => {
    const { finish } = await overwrite(env, "lost");
    leave();
    confirm(discard);
    if (!env) click("새 요청");
    await finish();
    expect(screen.queryByText(uncertain)).toBeNull();
    expect(await quit()).toEqual([true]);
  });
}

test.each(["request", "copy", "environment"])(
  "uncertain %s creation keeps the selected path across a list refresh and needs a new name for a second file",
  async (kind) => {
    const env = kind === "environment";
    const backend = new FakeBackend();
    const path = (name: string) => (env ? `env/${name}.json` : `${name}.request.json`);
    const source = JSON.stringify(fileFromDraft({ ...emptyDraft(), url: original }, "prior"));
    backend.seed(project, path("stage"), source);
    const tabs = useApiTabs.getState();
    if (kind === "copy") tabs.openFile(project, path("prior"), source, backend.seed(project, path("prior"), source));
    if (kind === "request") tabs.openNew(project);
    render(
      <ApiBackendProvider backend={backend}>
        {env ? <EnvEditor root={project} /> : <ApiWorkspace />}
      </ApiBackendProvider>,
    );
    if (env) await screen.findByRole("option", { name: "stage" });
    click(env ? "새 환경" : "새 요청으로 저장");
    const field = env ? "환경 이름" : "요청 이름";
    change(field, "stage");
    const save = () =>
      act(async () => {
        if (env) click("환경 저장");
        else confirm("저장");
      });
    const finish = delaySave(backend, "lost");
    await save();
    await finish();
    expect(backend.write.mock.calls[0]![1]).toBe(path("stage (2)"));
    await act(async () => bumpCollections());
    expect(backend.write).toHaveBeenCalledOnce();
    await save();
    expect(backend.text(project, path("stage (3)"))).toBeUndefined();
    expect(backend.write).toHaveBeenCalledOnce();
    expect(backend.review).not.toHaveBeenCalled();
    expect(screen.getByLabelText(field)).toHaveValue("stage");
    change(field, "other");
    await save();
    expect(backend.write.mock.calls[1]![1]).toBe(path("other"));
    expect(backend.review).toHaveBeenCalledOnce();
    expect(backend.review.mock.calls[0]![1]).toBe(path("other"));
    expect(backend.send).not.toHaveBeenCalled();
  },
);

test("an unconfirmed new request keeps its chosen name and target across a tab switch", async () => {
  const backend = new FakeBackend();
  const key = useApiTabs.getState().openNew(project);
  render(
    <ApiBackendProvider backend={backend}>
      <ApiWorkspace />
    </ApiBackendProvider>,
  );
  const finish = delaySave(backend, "lost");
  click("저장");
  change("요청 이름", "chosen");
  await act(async () => {
    confirm("저장");
  });
  click("새 요청");
  await finish();
  expect(await quit()).toEqual([false]);
  act(() => useApiTabs.getState().select(key));
  click("저장");
  expect(screen.getByLabelText("요청 이름")).toHaveValue("chosen");
  await act(async () => {
    confirm("저장");
  });
  expect(backend.write).toHaveBeenCalledOnce();
  expect(backend.review).not.toHaveBeenCalled();
  confirm("취소");
  expect(await quit()).toEqual([false]);
});

test("after a lost reply, a row identified as secret stays protected on a manual retry", async () => {
  const backend = new FakeBackend();
  render(
    <ApiBackendProvider backend={backend}>
      <EnvEditor root={personal} />
    </ApiBackendProvider>,
  );
  await act(async () => {});
  click("새 환경");
  click("변수 추가");
  change("변수 1 이름", "opaque");
  change("변수 1 값", "ghp_abcdefghijklmnop1234");
  const finish = delaySave(backend, "offline");
  click("환경 저장");
  change("변수 1 값", "another fixture");
  await finish();
  expect(screen.getByLabelText("변수 1 값")).toHaveValue("another fixture");
  await act(async () => {
    click("환경 저장");
  });
  expect(backend.write).toHaveBeenCalledTimes(2);
  for (const call of backend.write.mock.calls) {
    expect(JSON.parse(call[2]).variables[0]).toMatchObject({ value: "", secret: true });
  }
});

const sourcePath = "stage.request.json";
const sourceText = JSON.stringify(fileFromDraft({ ...emptyDraft(), url: original }, "stage"));
function renderRequests(backend: FakeBackend) {
  render(
    <ApiBackendProvider backend={backend}>
      <ApiWorkspace />
    </ApiBackendProvider>,
  );
}
async function saveCopy(name: string) {
  click("새 요청으로 저장");
  change("요청 이름", name);
  await act(async () => {
    confirm("저장");
  });
}

test.each(["both", "created", "neither"])(
  "a retry cannot take another tab's target after external removal of %s files",
  async (removed) => {
    const backend = new FakeBackend();
    const reserved = backend.seed(project, sourcePath, sourceText);
    const first = useApiTabs.getState().openNew(project);
    const name = currentTab().name;
    render(
      <ApiBackendProvider backend={backend}>
        <CollectionTree root={project} />
        <ApiWorkspace />
      </ApiBackendProvider>,
    );
    await screen.findByRole("treeitem", { name: /^stage/ });
    change("URL", original);
    const finish = delaySave(backend, "lost");
    await saveCopy("stage");
    await finish();
    confirm("취소");
    await act(async () => bumpCollections());
    await act(async () => {
      fireEvent.click(screen.getByRole("treeitem", { name: /^stage \(2\)/ }));
    });
    change("URL", updated);
    const second = useApiTabs.getState().tabs[1]!;
    expect(second.path).toBe("stage (2).request.json");
    if (removed === "both") await backend.remove(project, sourcePath, reserved);
    if (removed !== "neither") await backend.remove(project, second.path!, second.digest!);
    act(() => useApiTabs.getState().select(first));
    await saveCopy("stage");
    expect(backend.write).toHaveBeenCalledOnce();
    expect(backend.review).not.toHaveBeenCalled();
    expect(currentTab().key).toBe(first);
    expect(screen.getByLabelText("요청 이름")).toHaveValue("stage");
    confirm("취소");
    click(name + " 닫기");
    confirm("변경 버리고 닫기");
    expect(useApiTabs.getState().tabs).toEqual([second]);
    expect(screen.getByLabelText("URL")).toHaveValue(updated);
    expect(await quit()).toEqual([false]);
  },
);

test.each(["same", "other"])("a create in another tab respects a pending save in the %s root", async (root) => {
  const backend = new FakeBackend();
  const tabs = useApiTabs.getState();
  tabs.openNew(project);
  renderRequests(backend);
  const finish = delaySave(backend, "success");
  await saveCopy("stage");
  try {
    const file = await backend.read(project, sourcePath);
    await backend.remove(project, sourcePath, file.digest);
    act(() => {
      tabs.openNew(root === "same" ? project : personal);
    });
    change("URL", updated);
    await saveCopy("stage");
    expect(backend.write).toHaveBeenCalledTimes(root === "same" ? 1 : 2);
    if (root === "same") {
      expect(screen.getByRole("dialog")).toHaveTextContent("다른 탭");
      confirm("취소");
    }
  } finally {
    await finish();
  }
  const after = useApiTabs.getState().tabs;
  expect(after[0]!.key).not.toBe(after[1]!.key);
  expect(backend.review).toHaveBeenCalledOnce();
  expect(after[1]!.draft.url).toBe(updated);
  expect(isDirty(after[1]!)).toBe(root === "same");
});

test("creating at the original path still uses the same target on a lost reply", async () => {
  const backend = new FakeBackend();
  useApiTabs.getState().openFile(project, sourcePath, sourceText, "removed");
  renderRequests(backend);
  const finish = delaySave(backend, "lost");
  await saveCopy("stage");
  await finish();
  expect(backend.write.mock.calls[0]![1]).toBe(sourcePath);
  expect(backend.write.mock.calls[0]![3]).toEqual({ kind: "absent" });
  await act(async () => {
    confirm("저장");
  });
  expect(backend.write).toHaveBeenCalledOnce();
  expect(backend.review).not.toHaveBeenCalled();
  expect(backend.files.size).toBe(1);
  confirm("취소");
  expect(await quit()).toEqual([false]);
});

test.each(["name", "list"])("replacing a reviewed source during %s cannot save an unseen revision", async (step) => {
  const backend = new FakeBackend();
  const digest = backend.seed(project, sourcePath, sourceText);
  useApiTabs.getState().openFile(project, sourcePath, sourceText, digest);
  renderRequests(backend);
  click("새 요청으로 저장");
  change("요청 이름", "candidate");
  if (step === "list") confirm("저장");
  act(() =>
    useApiTabs.getState().reload(currentTab().id, {
      text: JSON.stringify(fileFromDraft({ ...emptyDraft(), url: updated }, "changed")),
      digest: "new",
      reviewed: true,
    }),
  );
  await act(async () => {
    if (step === "name") confirm("저장");
  });
  expect(backend.write).not.toHaveBeenCalled();
  expect(backend.review).not.toHaveBeenCalled();
  expect(screen.getByLabelText("요청 이름")).toHaveValue("candidate");
  confirm("취소");
  expect(screen.getByLabelText("URL")).toHaveValue(updated);
});

test("a late write cannot bind an already open path to a second tab", () => {
  const tabs = useApiTabs.getState();
  const first = tabs.openNew(project);
  const active = tabs.openFile(project, sourcePath, sourceText, "second")!;
  tabs.setDraft(active, { ...emptyDraft(), url: updated });
  tabs.markSaved(currentTab().id, {
    path: sourcePath,
    name: "stage",
    text: sourceText,
    digest: "late",
    draft: currentTab().draft,
  });
  expect(currentTab().key).toBe(first);
  tabs.close(first);
  expect(useApiTabs.getState().tabs).toHaveLength(1);
  expect(currentTab().draft.url).toBe(updated);
  expect(isDirty(currentTab())).toBe(true);
});

test.each(["early", "mask", "move", "review"])(
  "a reload that changes project content before %s cannot reuse save consent",
  async (step) => {
    const backend = new FakeBackend();
    const draft = { ...emptyDraft(), url: original };
    draft.authKind = "bearer";
    draft.auths.bearer = { token: "owned fixture" };
    const text = JSON.stringify(fileFromDraft(draft, "stage"));
    const digest = backend.seed(project, sourcePath, text);
    useApiTabs.getState().openFile(project, sourcePath, text, digest, step !== "review");
    renderRequests(backend);
    const finish = delaySave(backend, "lost");
    click("저장");
    if (step === "review") confirm("검토하고 저장");
    confirm("가리고 저장");
    await finish();
    const replacement = JSON.stringify(
      fileFromDraft({ ...emptyDraft(), url: updated + "{{secret:owned}}" }, "external"),
    );
    backend.seed(project, sourcePath, replacement);
    const read = backend.read.getMockImplementation()!;
    let release!: () => void;
    const held = new Promise<void>((resolve) => {
      release = resolve;
    });
    backend.read.mockImplementationOnce(async (...args) => {
      const file = await read(...args);
      await held;
      return file;
    });
    click("다시 읽기");
    confirm("다시 읽기");
    expect(backend.read).toHaveBeenCalledOnce();
    if (step === "early") await act(async () => release());
    await saveCopy("candidate");
    if (step !== "early") await act(async () => release());
    expect(currentTab().reviewed).toBe(false);
    await act(async () => {
      if (step === "early") confirm("취소");
      else if (step === "review") confirm("검토하고 저장");
      else confirm(step === "move" ? "비밀로 옮기기" : "가리고 저장");
    });
    expect(backend.review).not.toHaveBeenCalled();
    expect(backend.write).toHaveBeenCalledOnce();
    expect(backend.setSecret).not.toHaveBeenCalled();
    expect(backend.send).not.toHaveBeenCalled();
    expect(currentTab().reviewed).toBe(false);
    if (step !== "early") {
      expect(screen.getByLabelText("요청 이름")).toHaveValue("candidate");
      await act(async () => {
        confirm("저장");
      });
      expect(screen.getByRole("dialog", { name: "검토하고 저장할까요?" })).toBeVisible();
      confirm("취소");
    }
  },
);

test("capacity is a pre-execution refusal while a missing result keeps the write uncertain", () => {
  const target = { name: "owned", path: "owned.json", kind: "absent" } as const;
  expect(failedWrite(target, new SendFailure("request_capacity")).unconfirmed).toBeUndefined();
  expect(failedWrite(target, new SendFailure("result_unknown")).unconfirmed).toEqual(target);
});
