import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, it } from "vitest";
import type { CollectionRoot } from "../../../rpc/gen/rpc";
import { ApiBackendProvider } from "./backend";
import { ImportDialog } from "./ImportDialog";
import { FakeBackend, textResponse } from "./test-backend";

afterEach(cleanup);
const personal = { kind: "personal" } as const;
const project = { kind: "project", projectId: "p1" } as const;
const har = JSON.stringify({
  log: {
    entries: [
      { request: { method: "GET", url: "https://x.test/one", headers: [], queryString: [] } },
      { request: { method: "GET", url: "https://x.test/two", headers: [], queryString: [] } },
    ],
  },
});
function setup(
  backend: FakeBackend,
  roots: { id: string; label: string; root: CollectionRoot }[] = [
    { id: "personal", label: "개인 컬렉션", root: personal },
  ],
) {
  const view = (open: boolean) => (
    <ApiBackendProvider backend={backend}>
      <ImportDialog open={open} onOpenChange={() => {}} roots={roots} />
    </ApiBackendProvider>
  );
  const { rerender, unmount } = render(view(true));
  return { show: (open: boolean) => rerender(view(open)), unmount };
}
async function preview() {
  fireEvent.change(screen.getByLabelText("가져올 내용"), { target: { value: har } });
  const button = screen.getByRole("button", { name: "미리보기" });
  await waitFor(() => expect(button).toBeEnabled());
  await userEvent.click(button);
  return screen.findByRole("list", { name: "만들 파일" });
}

it("a_failure_in_the_middle_removes_only_the_files_this_import_created", async () => {
  const user = userEvent.setup();
  const backend = new FakeBackend();
  backend.seed(personal, "keep.request.json", "keep");
  setup(backend);
  const files = await preview();
  const paths = within(files)
    .getAllByRole("listitem")
    .map((item) => item.textContent ?? "");
  expect(paths).toHaveLength(2);
  backend.failWrite.add(paths[1]!);
  await user.click(screen.getByRole("button", { name: "가져오기" }));
  const confirm = await screen.findByRole("dialog", { name: "가져오기를 끝내지 못했습니다" });
  expect(confirm).toHaveTextContent("이번에 만든 파일 1개를 지울까요?");
  // 확인 창은 한 번만(삭제는 확인 정책 always), 지우기 전에는 아무것도 지우지 않는다.
  expect(backend.remove).not.toHaveBeenCalled();
  await user.click(within(confirm).getByRole("button", { name: "만든 파일 지우기" }));
  await waitFor(() => expect(backend.remove).toHaveBeenCalledOnce());
  expect(backend.remove.mock.calls[0]!.slice(0, 2)).toEqual([personal, paths[0]]);
  expect(await screen.findByText("만든 파일 1개를 지웠습니다.")).toBeInTheDocument();
  expect([...backend.files.keys()]).toEqual(["~:keep.request.json"]);
});

it("keeping_created_files_lists_them_and_project_imports_do_not_record_review", async () => {
  const user = userEvent.setup();
  const backend = new FakeBackend();
  setup(backend, [
    { id: "personal", label: "개인 컬렉션", root: personal },
    { id: "p1", label: "devbox 프로젝트", root: project },
  ]);
  await preview();
  await user.selectOptions(screen.getByLabelText("저장할 곳"), "p1");
  await user.click(screen.getByRole("button", { name: "가져오기" }));
  await waitFor(() => expect(backend.write).toHaveBeenCalledTimes(2));
  expect(backend.write.mock.calls.every((call) => call[0] === project && call[3].kind === "absent")).toBe(true);
  expect(await screen.findByText("요청 2개를 가져왔습니다.")).toBeInTheDocument();
  // 미리보기는 파일 내용을 보여 주지 않으므로 검토는 기록하지 않는다(파일을 열어 확인할 때 기록).
  expect(backend.review).not.toHaveBeenCalled();
  // 기준은 데몬이 돌려주는 검토 상태다(FakeBackend.write는 데몬 쓰기와 같게 동작).
  for (const [, path] of backend.write.mock.calls) expect((await backend.read(project, path)).reviewed).toBe(false);
  // 다시 가져오면 같은 이름이 있어 실패 → 남기기를 고르면 남긴 파일을 보여 준다.
  backend.failWrite.add("x.test/GET -two.request.json");
  backend.files.clear();
  await preview();
  await user.click(screen.getByRole("button", { name: "가져오기" }));
  const confirm = await screen.findByRole("dialog", { name: "가져오기를 끝내지 못했습니다" });
  await user.click(within(confirm).getByRole("button", { name: "파일 남기기" }));
  expect(await screen.findByText(/남긴 파일: x\.test\/GET -one\.request\.json/)).toBeInTheDocument();
  expect(backend.remove).not.toHaveBeenCalled();
});

function pending<T>() {
  let finish!: (value: T) => void;
  let fail!: (cause: Error) => void;
  const promise = new Promise<T>((resolve, reject) => {
    finish = resolve;
    fail = reject;
  });
  return { promise, finish, fail };
}
const area = () => screen.getByLabelText("가져올 내용");
const edit = (value: string) => fireEvent.change(area(), { target: { value } });
const choose = (name: string, text: Promise<string>) =>
  fireEvent.change(screen.getByLabelText("파일에서 읽기"), { target: { files: [{ name, text: () => text }] } });
const urlButton = () => screen.getByRole("button", { name: "URL에서 받기" });
async function request(url: string) {
  fireEvent.change(screen.getByLabelText("OpenAPI URL"), { target: { value: url } });
  await waitFor(() => expect(urlButton()).toBeEnabled());
  fireEvent.click(urlButton());
}

it.each(["typing", "a newer file", "closing the dialog"])("a file read loses priority after %s", async (action) => {
  const backend = new FakeBackend();
  const { show } = setup(backend);
  edit("이전 글");
  const first = pending<string>();
  choose("old.har", first.promise);
  if (action === "typing") edit("최신 글");
  else if (action === "a newer file") {
    await act(async () => {
      choose("new.txt", Promise.resolve("최신 글"));
    });
  } else {
    show(false);
    show(true);
  }
  await act(async () => first.finish("늦은 파일"));
  expect(area()).toHaveValue(action === "closing the dialog" ? "이전 글" : "최신 글");
  expect(backend.write).not.toHaveBeenCalled();
});

it("the same file can be selected again after editing cancels its read", async () => {
  const backend = new FakeBackend();
  setup(backend);
  const first = pending<string>();
  const user = userEvent.setup();
  const file = new File(["다시 읽은 글"], "retry.txt", { type: "text/plain" });
  let reads = 0;
  Object.defineProperty(file, "text", {
    value: () => (++reads === 1 ? first.promise : Promise.resolve("다시 읽은 글")),
  });
  const input = screen.getByLabelText("파일에서 읽기");
  await user.upload(input, file);
  expect(reads).toBe(1);
  edit("직접 입력");
  await user.upload(input, file);
  expect(reads).toBe(2);
  await act(async () => first.finish("늦은 첫 번째 결과"));
  expect(area()).toHaveValue("다시 읽은 글");
  expect(backend.write).not.toHaveBeenCalled();
});

it("a failed file read leaves the draft in place, hides paths and ignores stale errors", async () => {
  setup(new FakeBackend());
  edit("최신 글");
  const failed = pending<string>();
  choose("bad.txt", failed.promise);
  await act(async () => failed.fail(new Error("private file path")));
  expect(screen.getByRole("alert")).toHaveTextContent("파일을 읽지 못했습니다");
  expect(document.body).not.toHaveTextContent("private file path");
  expect(area()).toHaveValue("최신 글");
  const stale = pending<string>();
  choose("stale.txt", stale.promise);
  edit("다음 글");
  await act(async () => stale.fail(new Error("late error")));
  expect(screen.queryByRole("alert")).toBeNull();
  expect(area()).toHaveValue("다음 글");
});

it.each(["typing", "a newer file", "closing the dialog", "unmounting"])(
  "a URL read loses priority after %s even if cancellation is ignored",
  async (action) => {
    const backend = new FakeBackend();
    const { show, unmount } = setup(backend);
    edit("이전 글");
    const old = pending<ReturnType<typeof textResponse>>();
    backend.reply = () => old.promise;
    await request("https://example.invalid/old.json");
    const signal = backend.send.mock.calls[0]![1];
    if (action === "typing") edit("최신 글");
    else if (action === "a newer file") {
      await act(async () => {
        choose("new.txt", Promise.resolve("최신 글"));
      });
    } else if (action === "unmounting") unmount();
    else {
      show(false);
      show(true);
    }
    await act(async () => old.finish(textResponse("늦은 문서")));
    if (action !== "unmounting") {
      expect(area()).toHaveValue(action === "closing the dialog" ? "이전 글" : "최신 글");
      expect(urlButton()).toBeEnabled();
    }
    expect(signal.aborted).toBe(true);
    expect(backend.write).not.toHaveBeenCalled();
  },
);

it("a later OpenAPI request replaces a pending file without writing the previous preview", async () => {
  const backend = new FakeBackend();
  const document = JSON.stringify({
    openapi: "3.0.3",
    info: { title: "fixture", version: "1" },
    servers: [{ url: "https://example.invalid" }],
    paths: { "/new": { get: {} } },
  });
  backend.reply = async () => textResponse(document);
  setup(backend);
  await preview();
  fireEvent.change(screen.getByLabelText("OpenAPI URL"), { target: { value: "https://example.invalid/new.json" } });
  const old = pending<string>();
  choose("old.har", old.promise);
  expect(screen.getByRole("button", { name: "가져오기" })).toBeDisabled();
  expect(screen.getByRole("button", { name: "미리보기" })).toBeDisabled();
  await act(async () => {
    fireEvent.click(urlButton());
  });
  await act(async () => old.finish("늦은 파일"));
  expect(area()).toHaveValue(document);
  fireEvent.click(screen.getByRole("button", { name: "미리보기" }));
  const files = screen.getByRole("list", { name: "만들 파일" });
  expect(within(files).getAllByRole("listitem")).toHaveLength(1);
  expect(files).toHaveTextContent("new");
  expect(backend.write).not.toHaveBeenCalled();
});

it("an obsolete URL failure cannot finish a newer read or replace its error", async () => {
  const backend = new FakeBackend();
  setup(backend);
  const first = pending<ReturnType<typeof textResponse>>();
  const second = pending<ReturnType<typeof textResponse>>();
  backend.reply = () => first.promise;
  await request("https://example.invalid/first");
  backend.reply = () => second.promise;
  await request("https://example.invalid/second");
  await act(async () => first.finish(textResponse("secret", 501)));
  expect(screen.queryByRole("alert")).toBeNull();
  expect(urlButton()).toBeDisabled();
  await act(async () => second.finish(textResponse("secret", 503)));
  expect(screen.getByRole("alert")).toHaveTextContent("HTTP 503");
  expect(document.body).not.toHaveTextContent("secret");
  expect(urlButton()).toBeEnabled();
});

it("closing the dialog while writing leaves the accepted import running once", async () => {
  const backend = new FakeBackend();
  const { show } = setup(backend);
  const saved = backend.write.getMockImplementation()!;
  const gate = pending<void>();
  backend.write.mockImplementationOnce(async (...args) => {
    await gate.promise;
    return saved(...args);
  });
  await preview();
  fireEvent.click(screen.getByRole("button", { name: "가져오기" }));
  expect(backend.write).toHaveBeenCalledOnce();
  show(false);
  show(true);
  expect(screen.getByRole("button", { name: "가져오기" })).toBeDisabled();
  await act(async () => gate.finish());
  expect(await screen.findByText("요청 2개를 가져왔습니다.")).toBeVisible();
  expect(backend.write).toHaveBeenCalledTimes(2);
  expect(backend.files.size).toBe(2);
});
