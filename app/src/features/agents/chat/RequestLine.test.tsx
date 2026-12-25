import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { ProjectWire } from "../../projects/test-wire";
import { chatTask, conversation } from "../test-fixtures";
import { ChatTab } from "./ChatTab";
import { feedOf } from "./feed";
import { openedOf } from "./opened";
import { fakeLayout } from "./test-layout";
import { answerRow, openFeed, requestRow, sizedList } from "./testing";

let sized: ReturnType<typeof sizedList>;
beforeEach(() => {
  localStorage.clear();
  openedOf("c").clear();
  fakeLayout();
  sized = sizedList({ width: 800, height: 600, row: 100 });
});
afterEach(cleanup);

const AT = [3, 7, 9];
const rowsWith = (requests: number[]) =>
  Array.from({ length: 10 }, (_, at) => (requests.includes(at) ? requestRow(at) : answerRow(at)));

async function mount(requests: number[]) {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <ChatTab task={chatTask("c")} />
    </RpcProvider>,
  );
  await openFeed(wire, "c", rowsWith(requests), { requests });
  let head = 1;
  const waiting = (next: number[]) =>
    act(async () => feedOf(wire.client, "c").accept(conversation("c", { requests: next, head: ++head })));
  return { wire, waiting };
}
const show = () => screen.queryByRole("button", { name: "요청 보기" });
const box = (position: number) => document.querySelector<HTMLElement>(`[data-row="${position}"]`);
const list = () => screen.getByRole("log");
/** Where a press led to: the head of a card, or its answers. */
const went = () => {
  const { activeElement } = document;
  const position = Number(activeElement?.closest<HTMLElement>("[data-row]")?.dataset.row);
  return activeElement?.hasAttribute("data-answers") ? `answers ${position}` : `head ${position}`;
};
const press = async () => {
  show()!.focus();
  await act(async () => fireEvent.click(show()!));
  await waitFor(() => expect(show()).not.toHaveFocus());
};
const composer = () => screen.getByRole("textbox", { name: "에이전트에게 보낼 지시" });
/** The box that is there before the words are: a new one is not read by every screen reader. */
const said = () => screen.getAllByRole("status").find((each) => each.parentElement!.contains(show()));

test("each press goes to the next request, and after the last to the first", async () => {
  // So low that no other card shows beside the one that was gone to.
  sized.view.height = 150;
  const { wire } = await mount(AT);
  list().scrollTop = 0;
  fireEvent.scroll(list());
  expect(screen.getByText("답을 기다리는 요청 3개")).toHaveAttribute("role", "status");
  expect(said()).not.toContainElement(show());
  for (const position of [3, 7, 9, 3]) {
    await press();
    expect(went()).toBe(`head ${position}`);
  }
  expect(wire.requests("agents.respond")).toHaveLength(0);
});

test("the first row of a conversation can be the oldest request", async () => {
  sized.view.height = 150;
  await mount([0, 5]);
  for (const position of [0, 5, 0]) {
    await press();
    expect(went()).toMatch(new RegExp(` ${position}$`));
  }
});

test("with the head of the card in view a press goes to its answers, and no button gets the focus", async () => {
  // The last pixel of the card is in view. [맨 아래로] takes no room inside the list.
  sized.view.height = 400;
  await mount([3]);
  const { scrollTop } = list();
  await press();
  expect(went()).toBe("answers 3");
  expect(list().scrollTop).toBe(scrollTop);
  expect(document.activeElement!.querySelector("button")).toHaveTextContent("이번만 허용");
  // The reader has gone away from it.
  list().scrollTop = 0;
  fireEvent.scroll(list());
  sized.view.height = 200;
  await press();
  expect(went()).toBe("head 3");
});

test("of a card higher than the list the first press shows the head and the second the answers", async () => {
  sized.view.height = 200;
  sized.tall.set(3, 2000);
  sized.tall.set(7, 2000);
  await mount([3, 7]);
  list().scrollTop = 0;
  fireEvent.scroll(list());
  const seen: string[] = [];
  for (let presses = 0; presses < 5; presses++) {
    await press();
    seen.push(went());
  }
  expect(seen).toEqual(["head 3", "answers 3", "head 7", "answers 7", "head 3"]);
});

test("a request that was answered meanwhile is passed over", async () => {
  const { waiting } = await mount(AT);
  await press();
  expect(went()).toBe("answers 3");
  await waiting([9]);
  expect(screen.getByText("답을 기다리는 요청 1개")).toBeInTheDocument();
  await press();
  expect(went()).toBe("head 9");
});

test("the line goes with the last request, and hands its focus to the composer", async () => {
  const { waiting } = await mount([3]);
  const status = screen.getByText("답을 기다리는 요청 1개");
  show()!.focus();
  await waiting([]);
  expect(show()).not.toBeInTheDocument();
  expect(status).toBeInTheDocument();
  expect(status).toBeEmptyDOMElement();
  await waitFor(() => expect(composer()).toHaveFocus());
  // A focus that is elsewhere stays there.
  await waiting([3]);
  box(3)!.focus();
  await waiting([]);
  expect(box(3)).toHaveFocus();
});

test("Esc anywhere in the list goes to the composer and answers nothing", async () => {
  const { wire } = await mount(AT);
  const list = screen.getByRole("log");
  for (const from of [list, box(3)!, screen.getAllByRole("button", { name: "거절" })[0]!]) {
    from.focus();
    // This one ends a composition.
    fireEvent.keyDown(from, { key: "Escape", isComposing: true });
    fireEvent.keyDown(from, { key: "Process", keyCode: 229 });
    expect(from).toHaveFocus();
    fireEvent.keyDown(from, { key: "Escape" });
    await waitFor(() => expect(composer()).toHaveFocus());
  }
  // Outside the list the key is not ours.
  show()!.focus();
  fireEvent.keyDown(show()!, { key: "Escape" });
  expect(show()).toHaveFocus();
  expect(wire.requests("agents.respond")).toHaveLength(0);
});
