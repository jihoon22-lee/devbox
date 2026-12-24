import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import { RpcError } from "../../../rpc/client";
import { type FirstAnswers, useAskFirst } from "./useAskFirst";

afterEach(cleanup);

const trust = (over: Record<string, unknown> = {}) =>
  new RpcError("agents.folder_trust", {
    folder: "/home/u/repo",
    files: [".codex/config.toml"],
    more: 0,
    digest: "d1",
    without: true,
    note: null,
    ...over,
  });
const running = (over: Record<string, unknown> = {}) =>
  new RpcError("agents.work_running", {
    state: "s1",
    turn: true,
    items: ["sleep 300"],
    total: 1,
    known: true,
    ...over,
  });

/** A request that is held until the test answers it. */
function requests() {
  const sent: { answers: FirstAnswers; resolve(value: string): void; reject(error: unknown): void }[] = [];
  const send = (answers: FirstAnswers) =>
    new Promise<string>((resolve, reject) => sent.push({ answers, resolve, reject }));
  return { sent, send };
}

function mount() {
  const hook: { current?: ReturnType<typeof useAskFirst> } = {};
  function Screen() {
    hook.current = useAskFirst();
    return <>{hook.current.dialogs}</>;
  }
  const view = render(<Screen key="a" />);
  return { hook, view, other: () => view.rerender(<Screen key="b" />) };
}

function start(screenOf: ReturnType<typeof mount>, verb: string, worktree?: { workdir?: string }) {
  const wire = requests();
  const outcome: { value?: string; error?: unknown; done: boolean } = { done: false };
  act(() => {
    void screenOf.hook.current!.run(verb, wire.send, worktree).then(
      (value) => Object.assign(outcome, { value, done: true }),
      (error) => Object.assign(outcome, { error, done: true }),
    );
  });
  const reject = (error: unknown) => act(async () => wire.sent.at(-1)!.reject(error));
  return { wire, outcome, reject };
}
const dialog = () => screen.getByRole("dialog");
const press = (name: string) => act(async () => within(dialog()).getByRole("button", { name }).click());
const cancel = () => within(dialog()).getByRole("button", { name: "취소" });

test("two questions in a row are both answered in the last request", async () => {
  const chat = mount();
  const { wire, outcome, reject } = start(chat, "보내기");
  await reject(trust());
  expect(screen.getByRole("dialog", { name: "이 폴더의 도구 설정을 쓸까요?" })).toBeInTheDocument();
  expect(cancel()).toHaveFocus();
  expect(chat.hook.current!.asking).toBe(true);
  await press("이 폴더의 설정을 쓰고 보내기");
  expect(wire.sent[1]!.answers).toEqual({ trust: { digest: "d1", answer: "use" } });
  await reject(running());
  expect(screen.getByRole("dialog", { name: "아직 실행 중인 작업이 있습니다" })).toBeInTheDocument();
  expect(cancel()).toHaveFocus();
  await press("모두 끝내고 보내기");
  expect(wire.sent[2]!.answers).toEqual({
    trust: { digest: "d1", answer: "use" },
    stopRunning: true,
    confirmed: "s1",
  });
  await act(async () => wire.sent[2]!.resolve("done"));
  await waitFor(() => expect(outcome).toEqual({ done: true, value: "done" }));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(chat.hook.current!.asking).toBe(false);
});

test("the next press starts with no answers", async () => {
  const chat = mount();
  const first = start(chat, "재연결");
  await first.reject(running());
  await press("모두 끝내고 재연결");
  await first.reject(new RpcError("internal"));
  const second = start(chat, "재연결");
  expect(second.wire.sent[0]!.answers).toEqual({});
});

test("a new list replaces the old one and waits for a new press", async () => {
  const chat = mount();
  const { wire, reject } = start(chat, "폐기");
  await reject(running());
  await press("모두 끝내고 폐기");
  // Locked while the answer is on its way.
  expect(within(dialog()).getByRole("button", { name: "모두 끝내고 폐기" })).toBeDisabled();
  await press("취소");
  expect(dialog()).toBeInTheDocument();
  await reject(running({ state: "s2", items: ["npm run dev"] }));
  expect(within(dialog()).getByText("npm run dev")).toBeInTheDocument();
  expect(within(dialog()).queryByText("sleep 300")).toBeNull();
  expect(cancel()).toHaveFocus();
  expect(wire.sent).toHaveLength(2);
  await press("모두 끝내고 폐기");
  expect(wire.sent[2]!.answers).toEqual({ stopRunning: true, confirmed: "s2" });
});

test("another error is thrown", async () => {
  const chat = mount();
  const { outcome, reject } = start(chat, "병합");
  const failure = new RpcError("agents.state_changed");
  await reject(failure);
  expect(outcome.error).toBe(failure);
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("cancelling answers nothing", async () => {
  const chat = mount();
  const { wire, outcome, reject } = start(chat, "보내기");
  await reject(trust({ without: false }));
  expect(within(dialog()).queryByRole("button", { name: "설정 없이 보내기" })).toBeNull();
  await press("취소");
  await waitFor(() => expect(outcome).toEqual({ done: true, value: undefined }));
  expect(wire.sent).toHaveLength(1);
});

test("the folder question names the folder, its files and the tool's sentence", async () => {
  const chat = mount();
  const { wire, reject } = start(chat, "시작");
  const files = Array.from({ length: 52 }, (_, i) => `file${i}`);
  await reject(trust({ files, more: 3, note: "이 도구는 훅도 읽습니다." }));
  const shown = within(dialog());
  expect(shown.getByText("/home/u/repo")).toBeInTheDocument();
  expect(shown.getByText("file49")).toBeInTheDocument();
  expect(shown.queryByText("file50")).toBeNull();
  expect(shown.getByText("외 5개")).toBeInTheDocument();
  expect(shown.getByText("이 도구는 훅도 읽습니다.")).toBeInTheDocument();
  expect(
    shown.getByText(
      "이 파일은 명령을 실행하거나, 묻지 않고 실행할 수 있는 명령을 늘릴 수 있습니다. 믿는 폴더일 때만 쓰세요.",
    ),
  ).toBeInTheDocument();
  expect(
    shown.getByText(
      "답은 이 폴더에 저장합니다. 파일의 내용이 바뀌어도 다시 묻지 않고, 새 설정 파일이 생기면 다시 묻습니다.",
    ),
  ).toBeInTheDocument();
  await press("설정 없이 시작");
  expect(wire.sent[1]!.answers).toEqual({ trust: { digest: "d1", answer: "without" } });
});

test("what still runs is listed, also what could not be told", async () => {
  const chat = mount();
  const { reject } = start(chat, "세션 끝내기");
  await reject(running({ total: 25, known: false, items: ["a", "a"] }));
  const shown = within(dialog());
  expect(shown.getByText("답변 중입니다. 계속하면 이 답변이 중단됩니다.")).toBeInTheDocument();
  expect(shown.getAllByText("a")).toHaveLength(2);
  expect(shown.getByText("외 23개")).toBeInTheDocument();
  expect(
    shown.getByText("실행 중인 것을 모두 확인하지 못했습니다. 보이지 않는 작업도 함께 끝날 수 있습니다."),
  ).toBeInTheDocument();
  expect(shown.getByRole("button", { name: "모두 끝내고 세션 끝내기" })).toBeInTheDocument();
});

test("another task in the screen's place takes the question with it", async () => {
  const chat = mount();
  const { wire, outcome, reject } = start(chat, "폐기");
  await reject(running());
  act(() => chat.other());
  await waitFor(() => expect(outcome).toEqual({ done: true, value: undefined }));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(wire.sent).toHaveLength(1);
});

test("a question that comes after the screen is gone is not asked", async () => {
  const chat = mount();
  const { outcome, reject } = start(chat, "보내기");
  act(() => chat.other());
  await reject(trust());
  await waitFor(() => expect(outcome).toEqual({ done: true, value: undefined }));
  expect(screen.queryByRole("dialog")).toBeNull();
});

const SHARED = "이 프로젝트에서 만드는 작업 폴더에도 같은 답을 씁니다. 다른 브랜치의 파일은 내용이 다를 수 있습니다.";

test("a task in a work folder is told its own folder beside the project's", async () => {
  const chat = mount();
  const { reject } = start(chat, "보내기", { workdir: "/home/u/trees/fix" });
  await reject(trust());
  expect(within(dialog()).getByText("/home/u/repo")).toBeInTheDocument();
  expect(within(dialog()).getByText("이 작업의 작업 폴더: /home/u/trees/fix")).toBeInTheDocument();
  expect(within(dialog()).getByText(SHARED)).toBeInTheDocument();
});

test("a start in a new work folder is told that the answer reaches the others", async () => {
  const chat = mount();
  const { reject } = start(chat, "시작", {});
  await reject(trust());
  expect(within(dialog()).getByText(SHARED)).toBeInTheDocument();
  expect(within(dialog()).queryByText(/이 작업의 작업 폴더/)).toBeNull();
});

test("a folder that is no work folder says neither", async () => {
  const chat = mount();
  const { reject } = start(chat, "보내기");
  await reject(trust());
  expect(within(dialog()).queryByText(SHARED)).toBeNull();
  expect(within(dialog()).queryByText(/이 작업의 작업 폴더/)).toBeNull();
});
