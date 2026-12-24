import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { ProjectWire } from "../../projects/test-wire";
import { chatTask, conversation } from "../test-fixtures";
import { ChatTab } from "./ChatTab";
import { feedOf } from "./feed";
import { openedOf } from "./opened";
import { fakeLayout } from "./test-layout";
import { answerRow, openFeed, requestRow, sizedList } from "./testing";

beforeEach(() => {
  localStorage.clear();
  openedOf("c").clear();
  fakeLayout();
  sizedList({ width: 800, height: 600, row: 100 });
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
const composer = () => screen.getByRole("textbox", { name: "에이전트에게 보낼 지시" });
/** The box that is there before the words are: a new one is not read by every screen reader. */
const said = () => screen.getAllByRole("status").find((each) => each.parentElement!.contains(show()));

test("each press goes to the next request, and after the last to the first", async () => {
  const { wire } = await mount(AT);
  expect(screen.getByText("답을 기다리는 요청 3개")).toHaveAttribute("role", "status");
  expect(said()).not.toContainElement(show());
  for (const position of [3, 7, 9, 3]) {
    show()!.focus();
    await act(async () => fireEvent.click(show()!));
    await waitFor(() => expect(box(position)).toHaveFocus());
  }
  expect(wire.requests("agents.respond")).toHaveLength(0);
});

test("the first row of a conversation can be the oldest request", async () => {
  await mount([0, 5]);
  for (const position of [0, 5, 0]) {
    await act(async () => fireEvent.click(show()!));
    await waitFor(() => expect(box(position)).toHaveFocus());
  }
});

test("a request that was answered meanwhile is passed over", async () => {
  const { waiting } = await mount(AT);
  show()!.focus();
  await act(async () => fireEvent.click(show()!));
  await waitFor(() => expect(box(3)).toHaveFocus());
  await waiting([9]);
  expect(screen.getByText("답을 기다리는 요청 1개")).toBeInTheDocument();
  show()!.focus();
  await act(async () => fireEvent.click(show()!));
  await waitFor(() => expect(box(9)).toHaveFocus());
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
