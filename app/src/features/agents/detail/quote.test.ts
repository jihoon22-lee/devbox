import { expect, test } from "vitest";
import { visibleText } from "../handover/compose";
import { instructionOf, terminalText } from "../quotes/quote";
import { quoteForPrompt, showControls } from "./quote";

const range = { side: "new" as const, from: 2, to: 2, text: "\x1b[31m" };
const notice = "제어 문자는 보이는 글자로 바꿔 적었습니다: ";

test("a quoted escape is visible after the fence", () => {
  expect(quoteForPrompt("a", range)).toBe("`a` L2:\n```\n␛[31m\n```\n" + notice + "␛ ESC\n");
});

test("every control except tab and line endings is replaced", () => {
  const all = Array.from({ length: 65 }, (_, i) => String.fromCharCode(i < 32 ? i : i + 95)).join("");
  const { text, names } = showControls(all);
  expect(text.match(/\p{Cc}/gu)).toEqual(["\t", "\n", "\r"]);
  expect(names).toHaveLength(62);
  expect(text).toContain("␡<U+0080>");
  expect(text).toContain("<U+009B>");
  expect(showControls("\x1b\x07\x1b\x7f\x9b").names).toEqual(["ESC", "BEL", "DEL", "<U+009B>"]);
});

test("path controls come first and only five distinct signs are explained", () => {
  expect(quoteForPrompt("a\x07", { ...range, text: "\x1b\x07\x7f\x9b\x00\x01" })).toBe(
    "`a␇` L2:\n```\n␛␇␡<U+009B>␀␁\n```\n" + notice + "␇ BEL, ␛ ESC, ␡ DEL, <U+009B>, ␀ NUL 등\n",
  );
});

test("file quotes and handovers show controls without rewriting typed instructions", () => {
  const source = { kind: "file" as const, path: "a\x07", from: 2 };
  expect(terminalText(source, range.text)).toBe(quoteForPrompt(source.path, range));
  const quote = { source, text: range.text, id: "id", masked: 0, note: "note\x07", atMs: 0 };
  expect(instructionOf("ask\x07", [quote])).toBe(
    "ask\x07\n\n[인용 1] a␇ 2줄\n```\n␛[31m\n```\n" + notice + "␇ BEL, ␛ ESC\nnote\x07",
  );
  expect(visibleText(range.text)).toBe("␛[31m");
});
