import { fireEvent, screen, waitFor } from "@testing-library/react";
import type { ContextSource } from "../../../rpc/gen/rpc";
import { partsOf, storedParts, useParts } from "../chat/parts/parts";
import { forgetWindow } from "../chat/submission";
import { button, mount } from "../chat/test-composer";
import { useDrafts, useSending } from "../detail/drafts";
import { writing } from "../detail/writing";
import { INPUT_BYTES, QUOTES } from "../limits";
import { hashOf, instructionOf } from "../quotes/quote";
import { AutoWire } from "../test-panes";
import { attachReferences } from "./attachments";
import { formatInstruction, plainInstruction } from "./model";

const draft = "사용자의 원래 지시";
const example: ContextSource = {
  kind: "file",
  target: "src/a.ts",
  projectId: "project",
  task: "original",
  start: 2,
  end: 2,
  excerpt: "sample-credential",
  revision: "unknown",
};
const attach = (items: ContextSource[], text = draft) => writing(() => attachReferences("c", items, text));
const quotes = () => partsOf("c").quotes;
beforeEach(() => {
  localStorage.clear();
  forgetWindow();
  useDrafts.setState({ text: {}, marks: {}, revisions: {} });
  useSending.setState({ keys: {} });
  useParts.setState({ parts: {}, conflicts: {} });
  useDrafts.getState().set("c", draft);
});

test.each(["file changed", "new secret"])(
  "sending a previously attached reference reviews the original · %s",
  async (reason) => {
    const file = { ...example, revision: await hashOf(example.excerpt) };
    expect(await attach([file])).toBe("added");
    expect(useDrafts.getState().text.c).toBe(draft);
    expect(storedParts("c")?.quotes).toEqual(quotes());
    const wire = new AutoWire();
    wire.handlers = {
      "secrets.mask": ({ text }) => {
        const value = String(text);
        const safe = reason === "new secret" ? value.replaceAll(file.excerpt, "[REDACTED]") : value;
        return { text: safe, count: Number(safe !== value) };
      },
      "folders.open": () => ({ id: "original-folder", path: "/fixture", git: true }),
      "folders.read": () => ({ text: "line 1\nreplacement\nprivate", unreadable: null }),
    };
    const chat = await mount({}, wire);
    chat.press();
    const dialog = await screen.findByRole("dialog", { name: "인용한 뒤 바뀐 내용이 있습니다" });
    expect(wire.requests("agents.submit")).toHaveLength(0);
    if (reason === "new secret") {
      expect(dialog).toHaveTextContent("[REDACTED]");
      expect(dialog).not.toHaveTextContent(file.excerpt);
    } else {
      expect(wire.request("folders.open").params).toEqual({ task: "original" });
      expect(wire.request("folders.read").params).toEqual({ view: "original-folder", path: "src/a.ts" });
      expect(dialog).toHaveTextContent(file.excerpt);
    }
    fireEvent.click(button(/^그때 내용으로 보내기$/));
    await chat.sent(1);
    const content = chat.params().content;
    if (content.type !== "text") throw new Error("expected text");
    expect(content.text).toContain(reason === "new secret" ? "[REDACTED]" : file.excerpt);
    expect(content.text).not.toMatch(/replacement|private/);
    if (reason === "new secret") expect(content.text).not.toContain(file.excerpt);
    expect(plainInstruction(content.text)).toBe(draft);
    await chat.answer();
  },
);

test("a collection is one write and one removable block, never a plain draft append", async () => {
  const sources = [example, { ...example, kind: "run" as const, target: "run-1", excerpt: "selected result" }];
  const write = vi.spyOn(Storage.prototype, "setItem");
  try {
    expect(await attach(sources)).toBe("added");
    expect(write.mock.calls.filter(([key]) => key === "devbox.agentParts")).toHaveLength(1);
  } finally {
    write.mockRestore();
  }
  expect(quotes()).toHaveLength(2);
  expect(instructionOf(draft, quotes())).toBe(formatInstruction(draft, { kind: "new", sources }));
  expect(useDrafts.getState().text.c).toBe(draft);
  expect(storedParts("c")?.quotes).toEqual(quotes());
  const stored = localStorage.getItem("devbox.agentParts")!;
  expect(stored.split(example.excerpt)).toHaveLength(2);
});

test("the byte and count limits and a failed storage write cannot leave a partial collection", async () => {
  expect(await attach([example, example], "가".repeat(Math.floor(INPUT_BYTES / 3)))).toBe("tooLong");
  expect(quotes()).toHaveLength(0);
  const write = vi.spyOn(Storage.prototype, "setItem").mockImplementationOnce(() => {
    throw new Error("full");
  });
  try {
    expect(await attach([example, example])).toBe("storage");
    expect(quotes()).toHaveLength(0);
  } finally {
    write.mockRestore();
  }
  expect(await attach(Array.from({ length: QUOTES - 1 }, () => example))).toBe("added");
  expect(await attach([example, example])).toBe("full");
  expect(storedParts("c")?.quotes).toHaveLength(QUOTES - 1);
});

test("a newly protected value after approval is reviewed again instead of sending the old approval", async () => {
  expect(await attach([example])).toBe("added");
  let protect = false;
  const wire = new AutoWire();
  wire.handlers = {
    "secrets.mask": ({ text }) =>
      protect && text === example.excerpt ? { text: "[REDACTED]", count: 1 } : { text, count: 0 },
  };
  const chat = await mount({}, wire);
  chat.press();
  await screen.findByRole("dialog", { name: "인용한 뒤 바뀐 내용이 있습니다" });
  protect = true;
  fireEvent.click(button(/^그때 내용으로 보내기$/));
  await waitFor(() => expect(screen.getByRole("dialog")).toHaveTextContent("[REDACTED]"));
  expect(wire.requests("agents.submit")).toHaveLength(0);
  fireEvent.click(button(/^취소$/));
  expect(useDrafts.getState().text.c).toBe(draft);
  expect(quotes()).toHaveLength(1);
});
