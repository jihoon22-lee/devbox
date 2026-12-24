import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { ProjectWire } from "../../projects/test-wire";
import { restorePreferences, setEnterSends } from "../../settings/preferences";
import { Compose } from "./Compose";
import { ComposeBox } from "./ComposeBox";
import { composingDrafts, useDrafts } from "./drafts";

test("the box says while its draft is being composed, also when it goes away in between", () => {
  const view = render(
    <ComposeBox draftId="a" placeholder="" onSubmit={() => {}}>
      {null}
    </ComposeBox>,
  );
  const box = screen.getByLabelText("에이전트에게 보낼 지시");
  fireEvent.compositionStart(box);
  expect(composingDrafts.has("a")).toBe(true);
  fireEvent.compositionEnd(box);
  expect(composingDrafts.has("a")).toBe(false);
  fireEvent.compositionStart(box);
  view.unmount();
  expect(composingDrafts.has("a")).toBe(false);
});

async function instruction() {
  useDrafts.setState({ text: {}, revisions: {} });
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <Compose agentId="a1" />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  const box = screen.getByLabelText("에이전트에게 보낼 지시");
  fireEvent.change(box, { target: { value: "다음 지시" } });
  /** False when the browser is kept from its own action, a new line. */
  const enter = (more = {}) => {
    const native = fireEvent.keyDown(box, { key: "Enter", code: "Enter", ...more });
    fireEvent.keyUp(box, { key: "Enter", code: "Enter" });
    return native;
  };
  return { wire, box, enter };
}
const sends = (wire: ProjectWire) => wire.requests("agents.send");
afterEach(() => {
  act(() => setEnterSends(false));
  localStorage.clear();
});

test("with the setting on, Enter sends once without a new line and Shift+Enter sends nothing", async () => {
  setEnterSends(true);
  const { wire, box, enter } = await instruction();
  expect(box).toHaveAttribute("placeholder", "다음 지시를 쓰세요. Shift+Enter 줄바꿈, Enter 보내기");
  expect(screen.getByRole("button", { name: /^보내기/ })).toHaveTextContent(/^보내기 Enter$/);
  expect(enter({ shiftKey: true })).toBe(true);
  expect(sends(wire)).toHaveLength(0);
  expect(enter()).toBe(false);
  await waitFor(() => expect(sends(wire)).toHaveLength(1));
});

test("the input method's Enter sends nothing", async () => {
  setEnterSends(true);
  const { wire, box, enter } = await instruction();
  fireEvent.compositionStart(box);
  expect(enter({ key: "Process", keyCode: 229 })).toBe(true);
  fireEvent.compositionEnd(box);
  await act(async () => new Promise((resolve) => setTimeout(resolve, 0)));
  expect(sends(wire)).toHaveLength(0);
});

test("a change in another window holds for the same box at once", async () => {
  const stop = restorePreferences();
  const { wire, box, enter } = await instruction();
  expect(enter()).toBe(true);
  expect(sends(wire)).toHaveLength(0);
  act(() => {
    localStorage.setItem("devbox.enterSends", "true");
    window.dispatchEvent(new StorageEvent("storage", { key: "devbox.enterSends", newValue: "true" }));
  });
  expect(box).toHaveAttribute("placeholder", "다음 지시를 쓰세요. Shift+Enter 줄바꿈, Enter 보내기");
  expect(enter()).toBe(false);
  await waitFor(() => expect(sends(wire)).toHaveLength(1));
  stop();
});

test("a send waiting for a composition does not go to the draft the box shows next", async () => {
  useDrafts.setState({ text: { a: "앞 작업의 지시", b: "다음 작업의 초안" }, revisions: {} });
  const sent = vi.fn();
  const node = (draftId: string) => (
    <ComposeBox draftId={draftId} placeholder="" onSubmit={sent}>
      {null}
    </ComposeBox>
  );
  const view = render(node("a"));
  const box = screen.getByLabelText("에이전트에게 보낼 지시");
  fireEvent.compositionStart(box);
  fireEvent.keyDown(box, { key: "Process", code: "Enter", keyCode: 229, ctrlKey: true, isComposing: true });
  fireEvent.compositionEnd(box);
  view.rerender(node("b"));
  await act(async () => new Promise((resolve) => setTimeout(resolve, 0)));
  expect(sent).not.toHaveBeenCalled();
});
