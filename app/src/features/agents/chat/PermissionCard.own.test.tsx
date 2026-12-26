import { cleanup, screen, within } from "@testing-library/react";
import type { RequestState } from "../../../rpc/gen/rpc";
import {
  box,
  button,
  type CardBody,
  card,
  changes,
  expectOff,
  expectOn,
  file,
  freshCards,
  mountCards as mount,
  permission,
  plus,
  press,
  refused,
} from "./test-card";

let later: ReturnType<typeof freshCards>["later"];
beforeEach(() => {
  ({ later } = freshCards());
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("the choices of a tool the user registered", () => {
  const options = [
    { value: "0", label: "Allow", refuses: false },
    { value: "1", label: "Ask the captain", refuses: false },
    { value: "2", label: "No, thanks", refuses: true },
  ];
  const named = (over: Partial<CardBody> = {}, shown?: string) =>
    card(1, { answers: ["refuse"], options, ...over }, shown);
  const chosen = (value: string) => ({ type: "fields", fields: [{ name: "option", values: [value] }] });
  /** Without the [복사] every row has. */
  const names = (position: number) =>
    within(box(position) as HTMLElement)
      .getAllByRole("button")
      .map((each) => each.textContent)
      .filter((name) => name !== "복사");
  const LINE = "이 단추의 말은 도구가 정했습니다. 거절이라고 밝히지 않은 것은 계속 허용하는 것일 수 있습니다.";
  const theirs = () => within(screen.getByRole("group", { name: LINE }));
  /** The one outside of the tool's own. */
  const ours = () => {
    const [button, ...more] = screen
      .getAllByRole("button", { name: "거절" })
      .filter((each) => !theirs().queryAllByRole("button").includes(each));
    expect(more).toHaveLength(0);
    return button!;
  };

  test("have the tool's own words, and the one that is pressed is sent", async () => {
    const chat = await mount([named()]);
    expect(names(1)).toEqual(["Allow", "Ask the captain", "No, thanks", "거절"]);
    expect(
      theirs()
        .getAllByRole("button")
        .map((each) => each.textContent),
    ).toEqual(["Allow", "Ask the captain", "No, thanks"]);
    await later(600);
    await press(button("Ask the captain"));
    expect(chat.sent()[0]).toMatchObject({ params: { request: "r1", answer: chosen("1") } });
  });

  test("allow nothing before all of the change is shown, and refuse at once", async () => {
    const chat = await mount([named({ ask: changes(file(plus(2001))) })]);
    await later(600);
    expectOff(button("Allow"));
    await press(button("Ask the captain"));
    expect(chat.sent()).toHaveLength(0);
    expectOn(button("No, thanks"));
    await press(button("No, thanks"));
    expect(chat.sent()[0]).toMatchObject({ params: { answer: chosen("2") } });
  });

  test("never pass for our refusal", async () => {
    const chat = await mount([named({ options: [{ value: "0", label: "거절", refuses: false }] })]);
    const theirOwn = theirs().getByRole("button", { name: "거절" });
    // Held back like any other yes; ours refuses at once.
    await press(theirOwn);
    expect(chat.sent()).toHaveLength(0);
    await press(ours());
    expect(chat.sent()[0]).toMatchObject({ params: { answer: { type: "choice", choice: "refuse" } } });
  });

  test("leave a refusal for this once beside one that lasts", async () => {
    const chat = await mount([named({ options: [options[0]!, { value: "1", label: "Never", refuses: true }] })]);
    expect(names(1)).toEqual(["Allow", "Never", "거절"]);
    await press(ours());
    expect(chat.sent()[0]).toMatchObject({ params: { answer: { type: "choice", choice: "refuse" } } });
  });

  test("are two where two have the same words", async () => {
    const twins = ["0", "1"].map((value) => ({ value, label: "Allow", refuses: false }));
    const chat = await mount([named({ options: twins })]);
    await later(600);
    const [, second] = theirs().getAllByRole("button", { name: "Allow" });
    await press(second!);
    expect(chat.sent()[0]).toMatchObject({ params: { answer: chosen("1") } });
  });

  test("are not there where not all can be shown, nor for another tool", async () => {
    await mount([card(1, { answers: ["refuse"], options, ask: permission({ subject: "" }) }), card(2)]);
    expect(names(1)).toEqual(["거절"]);
    expect(names(2)).toEqual(["이번만 허용", "거절"]);
    expect(screen.queryByText(LINE)).toBeNull();
  });

  test("are named as the tool's once one was chosen", async () => {
    const answered = (value: string): RequestState => ({
      type: "answered",
      answer: chosen(value) as Extract<RequestState, { type: "answered" }>["answer"],
    });
    await mount([
      named({ state: answered("1") }),
      card(2, { answers: ["refuse"], options, state: answered("2") }),
      card(3, { answers: ["refuse"], options, state: refused }),
    ]);
    const lines = [
      "도구의 단추로 답함: Ask the captain (거절이라고 밝히지 않은 답)",
      "도구의 단추로 거절함: No, thanks",
      "거절함",
    ];
    for (const [at, line] of lines.entries())
      expect(within(box(at + 1) as HTMLElement).getByText(line)).toBeInTheDocument();
  });
});
