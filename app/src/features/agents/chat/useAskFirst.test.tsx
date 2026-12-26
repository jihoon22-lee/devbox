import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { RpcError } from "../../../rpc/client";
import { fakeClock } from "./test-layout";
import { type FirstAnswers, useAskFirst, type Widening } from "./useAskFirst";

let clock: ReturnType<typeof fakeClock>;
beforeEach(() => {
  clock = fakeClock();
});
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

function start(screenOf: ReturnType<typeof mount>, verb: string, worktree?: { workdir?: string }, widen?: Widening) {
  const wire = requests();
  const outcome: { value?: string; error?: unknown; done: boolean } = { done: false };
  act(() => {
    void screenOf.hook.current!.run(verb, wire.send, worktree, widen).then(
      (value) => Object.assign(outcome, { value, done: true }),
      (error) => Object.assign(outcome, { error, done: true }),
    );
  });
  const reject = (error: unknown) => act(async () => wire.sent.at(-1)!.reject(error));
  return { wire, outcome, reject };
}
const dialog = () => screen.getByRole("dialog");
const click = (name: string) => act(async () => within(dialog()).getByRole("button", { name }).click());
/** Once the buttons have stood for a while. */
const press = async (name: string) => {
  await clock.later();
  await click(name);
};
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
  expect(within(dialog()).getByRole("button", { name: "모두 끝내고 폐기" })).toHaveAttribute("aria-disabled", "true");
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

test("the second click of a double click answers no question that has just come", async () => {
  const chat = mount();
  const { wire, reject } = start(chat, "보내기");
  const early = async (name: string) => {
    act(() => within(dialog()).getByRole("button", { name }).focus());
    await click(name);
    // Nor does the Enter after it.
    expect(cancel()).toHaveFocus();
    await clock.later(200);
    await click(name);
  };
  await reject(trust());
  await early("이 폴더의 설정을 쓰고 보내기");
  await early("설정 없이 보내기");
  expect(wire.sent).toHaveLength(1);
  await press("설정 없이 보내기");
  await reject(running());
  await early("모두 끝내고 보내기");
  expect(wire.sent).toHaveLength(2);
  await press("모두 끝내고 보내기");
  // Another list in the same place is read again.
  await reject(running({ state: "s2" }));
  await early("모두 끝내고 보내기");
  expect(wire.sent).toHaveLength(3);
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

test("a folder is asked about where nobody knows what the tool reads in it", async () => {
  const note = "Devbox는 이 도구가 폴더의 어떤 설정을 쓰는지 모릅니다. 믿는 폴더에서만 쓰세요.";
  const chat = mount();
  const { wire, reject } = start(chat, "시작", {});
  await reject(trust({ files: [], without: false, note }));
  const shown = within(screen.getByRole("dialog", { name: "이 폴더에서 이 도구를 쓸까요?" }));
  for (const text of [
    "/home/u/repo",
    note,
    "답은 이 폴더에 저장하고 다시 묻지 않습니다. 대화의 폴더 줄에서 [바꾸기]를 누르면 저장한 답을 지우고 다시 묻습니다. 도구 프로필의 acp를 바꿔도 다시 묻습니다.",
    "이 프로젝트에서 만드는 작업 폴더에도 같은 답을 씁니다.",
  ])
    expect(shown.getByText(text)).toBeInTheDocument();
  // Nothing is said of files that nobody has seen.
  expect(dialog().textContent).not.toMatch(/파일/);
  expect(shown.queryByRole("list")).toBeNull();
  expect(shown.queryByRole("button", { name: /설정 없이/ })).toBeNull();
  await press("이 폴더에서 시작");
  expect(wire.sent[1]!.answers).toEqual({ trust: { digest: "d1", answer: "use" } });
});

test("what still runs is listed, also what could not be told", async () => {
  const chat = mount();
  const { reject } = start(chat, "세션 끝내기");
  await reject(running({ total: 25, known: false, items: ["a", "a"] }));
  const shown = within(dialog());
  expect(shown.getByText("답변 중입니다. 계속하면 이 답변이 중단됩니다.")).toBeInTheDocument();
  expect(shown.getAllByText("a")).toHaveLength(2);
  expect(shown.getByText("외 23개")).toBeInTheDocument();
  expect(shown.getByText("이 작업들이 새로 실행하는 프로그램도 함께 끝납니다.")).toBeInTheDocument();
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

describe("a permission that allows more", () => {
  const widens = () => new RpcError("agents.setting_widens", {});
  const more: Widening = { now: "읽기만", next: "모두 허용", note: "묻지 않고 씁니다", known: true };
  const yes = () => within(dialog()).getByRole("button", { name: "권한 넓히기" });

  test("is asked about first, and the last request has all the answers", async () => {
    const chat = mount();
    const { wire, outcome, reject } = start(chat, "적용", undefined, more);
    expect(wire.sent[0]!.answers).toEqual({});
    await reject(widens());
    expect(screen.getByRole("dialog", { name: "권한을 넓힐까요?" })).toBeInTheDocument();
    // Read out with the title: the focus is on [취소].
    expect(dialog()).toHaveAccessibleDescription(
      ["지금: 읽기만", "바꾼 뒤: 모두 허용", "묻지 않고 씁니다", "이 대화에만 적용합니다."].join("\n"),
    );
    expect(cancel()).toHaveFocus();
    await press("권한 넓히기");
    await reject(trust());
    await press("이 폴더의 설정을 쓰고 적용");
    await reject(running());
    await press("모두 끝내고 적용");
    expect(wire.sent[3]!.answers).toEqual({
      widen: true,
      trust: { digest: "d1", answer: "use" },
      stopRunning: true,
      confirmed: "s1",
    });
    await act(async () => wire.sent[3]!.resolve("done"));
    expect(outcome.value).toBe("done");
  });

  test("a press meant for what stood there before allows nothing, nor does a held key", async () => {
    const chat = mount();
    const { wire, reject } = start(chat, "적용", undefined, more);
    await reject(widens());
    // The pointer takes the focus along: the next Enter would be a yes.
    act(() => yes().focus());
    await click("권한 넓히기");
    expect(cancel()).toHaveFocus();
    await clock.later(400);
    expect(yes()).toHaveAttribute("aria-disabled", "true");
    await click("권한 넓히기");
    // It moved under the pointer: counted again.
    clock.place.y = 300;
    await clock.later(200);
    await click("권한 넓히기");
    expect(wire.sent).toHaveLength(1);
    // Not cancelled, the browser would press the button.
    for (const key of ["Enter", " "]) {
      expect(fireEvent.keyDown(yes(), { key, repeat: true })).toBe(false);
      expect(fireEvent.keyDown(cancel(), { key, repeat: true })).toBe(false);
    }
    await press("권한 넓히기");
    expect(wire.sent[1]!.answers).toEqual({ widen: true });
    // Its answer is on the way.
    await press("권한 넓히기");
    await press("취소");
    expect(wire.sent).toHaveLength(2);
    expect(dialog()).toBeInTheDocument();
  });

  test("one that cannot be compared is not called wider, and an open request is told of", async () => {
    const chat = mount();
    const { reject } = start(chat, "적용", undefined, { ...more, known: false, requests: true });
    await reject(widens());
    expect(screen.getByRole("dialog", { name: "권한을 바꿀까요?" })).toBeInTheDocument();
    expect(within(dialog()).getByRole("button", { name: "권한 바꾸기" })).toBeInTheDocument();
    expect(dialog()).toHaveAccessibleDescription(
      [
        "지금: 읽기만",
        "지금 권한을 목록과 견줄 수 없어 확인합니다.",
        "바꾼 뒤: 모두 허용",
        "묻지 않고 씁니다",
        "이 대화에만 적용합니다.",
        "지금 답을 기다리는 요청에는 따로 답해야 합니다.",
      ].join("\n"),
    );
  });

  test("a request that did not say what it widens gets the refusal", async () => {
    const chat = mount();
    const { outcome, reject } = start(chat, "보내기");
    const failure = widens();
    await reject(failure);
    expect(outcome.error).toBe(failure);
    expect(screen.queryByRole("dialog")).toBeNull();
  });
});
