import { turnQuote } from "../detail/quote";
import { sourceText } from "./quote";

test("a turn keeps only the line numbers in the reported difference", () => {
  const where = { task: "t", turn: "2", path: "src/a.rs" };
  const numbered = turnQuote(where, { text: "글", side: "new", from: 6, to: 7 });
  expect(numbered).toEqual({ source: { ...where, kind: "turn", side: "new", from: 6, to: 7 }, raw: "글" });
  expect(sourceText(numbered.source)).toContain("6–7줄");
  const plain = turnQuote(where, { text: "글" });
  expect(plain).toEqual({ source: { ...where, kind: "turn" }, raw: "글" });
  expect(sourceText(plain.source)).toBe("src/a.rs(도구가 알린 편집)");
});
