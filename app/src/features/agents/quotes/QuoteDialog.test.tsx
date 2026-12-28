import { EditorView } from "@codemirror/view";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { newLeaf } from "../../../workbench/layout";
import { resetWorkbench, useWorkbench } from "../../../workbench/store";
import { FolderChanges } from "../../folders/FolderChanges";
import { FolderFile } from "../../folders/FolderFile";
import { file } from "../../folders/test-wire";
import { partsOf, useParts } from "../chat/parts/parts";
import { forgetWindow } from "../chat/submission";
import { button, mount } from "../chat/test-composer";
import { sizedList } from "../chat/testing";
import { useDrafts, useSending } from "../detail/drafts";
import { chatTask } from "../test-fixtures";
import { AutoWire } from "../test-panes";
import { QUOTE_REFUSED } from "./addQuote";
import { QuoteDialog } from "./QuoteDialog";
import { hashOf } from "./quote";

const task = chatTask("c");
const patch = "diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -1 +1 @@\n-old\n+new\n";
const note = { kind: "note", root: "vault", path: "n.md", from: 1, to: 2 } as const;
const terminal = { kind: "terminal", title: "shell" } as const;
function fixture() {
  const wire = new AutoWire();
  wire.handlers = {
    "agents.list": () => ({ items: [task, chatTask("d"), chatTask("z", "closed")] }),
    "folders.changes": () => ({ items: [{ path: "f", status: "modified" }] }),
    "folders.patch": () => ({ patch }),
    "folders.open": () => ({ id: "folder", path: "/fixture/worktree", git: true }),
    "notes.read": () => ({ path: "n.md", text: "첫 줄\n둘째 줄" }),
    "folders.read": () => file("new\nsecond"),
    "secrets.mask": ({ text }) => ({
      text: String(text).replaceAll("secret", "[REDACTED]"),
      count: String(text).includes("secret") ? 1 : 0,
    }),
  };
  return wire;
}
function panes(two = false) {
  const a = newLeaf({ kind: "agent", id: "c" });
  const b = newLeaf({ kind: "agent", id: "d" });
  useWorkbench.setState({
    layout: {
      active: "tab",
      recent: ["tab"],
      tabs: [{ id: "tab", focused: "c", root: two ? { kind: "split", dir: "row", ratio: 0.5, a, b } : a }],
    },
  });
}
beforeEach(() => {
  localStorage.clear();
  forgetWindow();
  useDrafts.setState({ text: {}, marks: {}, revisions: {} });
  useSending.setState({ keys: {} });
  useParts.setState({ parts: {} });
  sizedList({ width: 800, height: 700, row: 100 });
  panes();
});
afterEach(() => resetWorkbench());
const insert = async () => {
  const add = await screen.findByRole("button", { name: "초안에 넣기" });
  await waitFor(() => expect(add).not.toHaveAttribute("aria-disabled", "true"));
  await act(async () => fireEvent.click(add));
};
async function readyDialog() {
  const wire = fixture();
  const close = vi.fn();
  const view = render(
    <RpcProvider client={wire.client}>
      <QuoteDialog source={terminal} raw="대기" onClose={close} />
    </RpcProvider>,
  );
  const add = await screen.findByRole("button", { name: "초안에 넣기" });
  await waitFor(() => expect(add).not.toHaveAttribute("aria-disabled", "true"));
  return { add, close, wire, view };
}
test("insertion waits for the draft lock and ignores a second click", async () => {
  const { add, close } = await readyDialog();
  await act(async () => {
    await navigator.locks.request("devbox.agentDrafts", () => {
      fireEvent.click(add);
      fireEvent.click(add);
      expect(partsOf("c").quotes).toHaveLength(0);
      expect(close).not.toHaveBeenCalled();
    });
  });
  expect(partsOf("c").quotes).toHaveLength(1);
  expect(close).toHaveBeenCalledOnce();
});
test.each(["cancel", "unmount", "disconnect"])("no waiting quote after %s", async (way) => {
  const { add, view, wire } = await readyDialog();
  await act(async () => {
    await navigator.locks.request("devbox.agentDrafts", () => {
      fireEvent.click(add);
      if (way === "unmount") view.unmount();
      else if (way === "disconnect") wire.close();
      else fireEvent.click(button(/^취소$/));
    });
  });
  expect(partsOf("c").quotes).toHaveLength(0);
  expect(localStorage.getItem("devbox.agentParts")).toBeNull();
});
test("a denied insertion lock leaves the preview available for another try", async () => {
  const { add, close } = await readyDialog();
  vi.spyOn(navigator.locks, "request").mockRejectedValueOnce(new Error("denied"));
  fireEvent.click(add);
  expect(await screen.findByText(QUOTE_REFUSED.storage)).toBeVisible();
  expect(close).not.toHaveBeenCalled();
  expect(partsOf("c").quotes).toHaveLength(0);
  await insert();
  expect(partsOf("c").quotes).toHaveLength(1);
  expect(close).toHaveBeenCalledOnce();
});
test("the preview waits for a fresh mask after reconnect", async () => {
  const wire = fixture();
  const close = vi.fn();
  render(
    <RpcProvider client={wire.client}>
      <QuoteDialog source={terminal} raw="first preview" onClose={close} />
    </RpcProvider>,
  );
  await screen.findByText("first preview");
  const add = button(/^초안에 넣기/);
  await waitFor(() => expect(add).not.toHaveAttribute("aria-disabled", "true"));
  delete wire.handlers["secrets.mask"];
  await act(async () => wire.close());
  await act(async () => wire.connect());
  await waitFor(() => expect(wire.requests("secrets.mask")).toHaveLength(2));
  expect(screen.queryByText("first preview")).toBeNull();
  fireEvent.click(add);
  expect(close).not.toHaveBeenCalled();
  await act(async () =>
    wire.deliver({ type: "response", id: wire.request("secrets.mask", 1).id, error: { code: "secrets_locked" } }),
  );
  expect(await screen.findByText(QUOTE_REFUSED.locked)).toBeVisible();
  expect(add).toHaveAttribute("aria-disabled", "true");
  expect(partsOf("c").quotes).toHaveLength(0);
});
test.each(["c", "d"])("duplicate task labels identify the destination %s", async (id) => {
  panes(true);
  const wire = fixture();
  wire.handlers["agents.list"] = () => ({ items: [task, { ...task, id: "d" }] });
  render(
    <RpcProvider client={wire.client}>
      <QuoteDialog source={terminal} raw="선택" onClose={vi.fn()} />
    </RpcProvider>,
  );
  await screen.findAllByText(/작업 c.*fixture/);
  const options = screen.getAllByRole("option").slice(1);
  expect(options[0]?.textContent).not.toBe(options[1]?.textContent);
  expect(options[1]?.textContent).toContain("d");
  fireEvent.change(screen.getByLabelText("받을 작업"), { target: { value: id } });
  await insert();
  expect(partsOf(id).quotes).toHaveLength(1);
  expect(partsOf(id === "c" ? "d" : "c").quotes).toHaveLength(0);
});
test("a_quote_goes_to_one_task", async () => {
  panes(true);
  useDrafts.getState().set("c", "그대로");
  const wire = fixture();
  const close = vi.fn();
  render(
    <RpcProvider client={wire.client}>
      <QuoteDialog source={terminal} raw={"secret\u202e"} onClose={close} />
    </RpcProvider>,
  );
  const select = await screen.findByLabelText("받을 작업");
  await screen.findByText(/작업 d.*fixture/);
  expect(screen.queryByText(/작업 z/)).toBeNull();
  expect(select).toHaveValue("");
  expect(document.body.textContent).not.toContain("secret");
  expect(await screen.findByText("[REDACTED]\\u{202e}")).toBeVisible();
  expect(button(/^초안에 넣기/)).toHaveAttribute("aria-disabled", "true");
  fireEvent.change(select, { target: { value: "d" } });
  await insert();
  expect(close).toHaveBeenCalledOnce();
  expect(partsOf("d").quotes).toMatchObject([{ text: "[REDACTED]\u202e", masked: 1 }]);
  expect(partsOf("c").quotes).toEqual([]);
  expect(useDrafts.getState().text.c).toBe("그대로");
});

test("an_unregistered_folder_can_be_quoted", async () => {
  const wire = fixture();
  render(
    <RpcProvider client={wire.client}>
      <FolderChanges view="folder" selected="f" onSelect={vi.fn()} lost={vi.fn()} />
    </RpcProvider>,
  );
  fireEvent.click(await screen.findByRole("button", { name: "변경 후 1줄" }));
  expect(screen.queryByRole("button", { name: /스테이징|커밋/ })).toBeNull();
  fireEvent.click(button(/^대화에 인용$/));
  await insert();
  expect(partsOf("c").quotes).toMatchObject([
    {
      source: { kind: "diff", view: "folder", path: "f", side: "new", from: 1, to: 1 },
      text: "new",
      hash: await hashOf("new"),
    },
  ]);
});
async function selectFile() {
  const editor = EditorView.findFromDOM(await screen.findByLabelText("f"))!;
  act(() => editor.dispatch({ selection: { anchor: 7, head: 10 } }));
}
test.each(["cancel", "escape", "close"])("the task picker alone owns a replacement until %s", async (way) => {
  const wire = fixture();
  const old = {
    id: "old",
    source: { kind: "file" as const, task: "c", path: "f", from: 1, to: 1 },
    text: "was",
    note: "의견",
    changed: "changed" as const,
    masked: 0,
    atMs: 1,
  };
  useParts.getState().change("c", (now) => ({ ...now, quotes: [old] }));
  const panel = render(
    <RpcProvider client={wire.client}>
      <FolderFile
        task={task}
        view="folder"
        path="f"
        lost={vi.fn()}
        reveal={{ line: 1, version: 1, replaceId: old.id }}
      />
    </RpcProvider>,
  );
  await selectFile();
  delete wire.handlers["secrets.mask"];
  fireEvent.click(button(/^지시에 인용$/));
  const { text } = wire.request("secrets.mask").params as { text: string };
  if (way === "close") panel.unmount();
  else if (way === "escape") fireEvent.keyDown(document, { key: "Escape" });
  else fireEvent.click(button(/^취소$/));
  await act(async () => wire.reply("secrets.mask", { text, count: 0 }));
  expect(partsOf("c").quotes).toEqual([old]);
});
test("quotes_become_one_instruction", async () => {
  const wire = fixture();
  const panel = render(
    <RpcProvider client={wire.client}>
      <FolderChanges task={task} view="folder" selected="f" onSelect={vi.fn()} lost={vi.fn()} />
    </RpcProvider>,
  );
  fireEvent.click(await screen.findByRole("button", { name: "변경 후 1줄" }));
  fireEvent.click(button(/^지시에 인용$/));
  await waitFor(() => expect(partsOf("c").quotes).toHaveLength(1));
  panel.rerender(
    <RpcProvider client={wire.client}>
      <FolderFile task={task} view="folder" path="f" lost={vi.fn()} />
    </RpcProvider>,
  );
  await selectFile();
  fireEvent.click(button(/^지시에 인용$/));
  await waitFor(() => expect(partsOf("c").quotes).toHaveLength(2));
  panel.rerender(
    <RpcProvider client={wire.client}>
      <QuoteDialog source={note} raw={"첫 줄\n둘째 줄"} onClose={vi.fn()} />
    </RpcProvider>,
  );
  await insert();
  const quotes = partsOf("c").quotes;
  expect(quotes.map((q) => q.hash)).toEqual(await Promise.all(["new", "second", "첫 줄\n둘째 줄"].map(hashOf)));
  panel.unmount();
  const chat = await mount({}, fixture());
  const comments = screen.getAllByLabelText(/^이 부분에 대한 의견/);
  fireEvent.change(comments[0]!, { target: { value: "첫 의견" } });
  fireEvent.change(comments[2]!, { target: { value: "둘째 의견" } });
  fireEvent.click(button(/^첫 줄$/));
  expect(screen.getByText(/둘째 줄/)).toBeVisible();
  chat.press();
  await chat.sent(1);
  expect(chat.params().content).toMatchObject({
    type: "text",
    text: "[인용 1] f 1줄(변경 뒤)\n```\nnew\n```\n첫 의견\n\n[인용 2] f 2줄\n```\nsecond\n```\n\n[인용 3] 노트 n.md 1–2줄\n```\n첫 줄\n둘째 줄\n```\n둘째 의견",
  });
  await chat.answer();
  expect(partsOf("c").quotes).toEqual([]);
});
test.each(["file", "diff", "note", "terminal"])("a_locked_store_says_why: %s", async (kind) => {
  const wire = fixture();
  delete wire.handlers["secrets.mask"];
  useDrafts.getState().set("c", "그대로");
  render(
    <RpcProvider client={wire.client}>
      {kind === "file" ? (
        <FolderFile task={task} view="folder" path="f" lost={vi.fn()} />
      ) : kind === "diff" ? (
        <FolderChanges task={task} view="folder" selected="f" onSelect={vi.fn()} lost={vi.fn()} />
      ) : (
        <QuoteDialog source={kind === "note" ? note : terminal} raw="secret" onClose={vi.fn()} />
      )}
    </RpcProvider>,
  );
  if (kind === "file") await selectFile();
  if (kind === "diff") fireEvent.click(await screen.findByRole("button", { name: "변경 후 1줄" }));
  if (kind === "file" || kind === "diff") fireEvent.click(button(/^지시에 인용$/));
  await waitFor(() => expect(wire.requests("secrets.mask")).toHaveLength(1));
  await act(async () =>
    wire.deliver({ type: "response", id: wire.request("secrets.mask").id, error: { code: "secrets_locked" } }),
  );
  expect(await screen.findByText(QUOTE_REFUSED.locked)).toBeVisible();
  expect(useDrafts.getState().text.c).toBe("그대로");
  expect(partsOf("c").quotes).toEqual([]);
  expect(localStorage.getItem("devbox.agentParts")).toBeNull();
});
