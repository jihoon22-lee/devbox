import { expect, test } from "vitest";

/** What only `guard.ts` may use: each is a function CodeMirror calls, or a listener, without the net. */
const forbidden = [
  /StateField\s*\.\s*define/,
  /\bViewPlugin\b/,
  /\bWidgetType\b/,
  /EditorView\s*\.\s*(decorations|updateListener|domEventHandlers|atomicRanges)\b/,
  /\btransactionFilter\b/,
  /\baddEventListener\b/,
  /\.on[a-z]+\s*=(?![=>])/,
];

function broken(file: string, text: string): string[] {
  const found = text
    .split("\n")
    .flatMap((line, index) =>
      forbidden.some((rule) => rule.test(line)) ? [`${file}:${index + 1}: ${line.trim()}`] : [],
    );
  const tooltip = text.split("\n").findIndex((line) => /\bshowTooltip\b/.test(line));
  if (tooltip >= 0 && !/\bbubble\(/.test(text)) found.push(`${file}:${tooltip + 1}: showTooltip without bubble(`);
  return found;
}

const sources = import.meta.glob<string>(["./**/*.{ts,tsx}", "!./**/*.test.{ts,tsx}", "!./guard.ts"], {
  query: "?raw",
  import: "default",
  eager: true,
});

test("the edit view's files go through guard.ts", () => {
  expect(Object.keys(sources)).toContain("./index.ts");
  expect(Object.entries(sources).flatMap(([file, text]) => broken(file, text))).toEqual([]);
});

test("the check names the file and line that break the rule", () => {
  const text = [
    "const a = StateField.define({});",
    "ViewPlugin.define(make);",
    "class W extends WidgetType {}",
    "EditorView.updateListener.of(run);",
    "EditorState.transactionFilter.of(run);",
    "element.addEventListener('click', run);",
    "element.onclick = run;",
    "if (element.onclick === run) return;",
    "showTooltip.of(tip);",
  ].join("\n");
  const found = broken("./bad.ts", text);
  expect(found.map((line) => line.split(":")[1])).toEqual(["1", "2", "3", "4", "5", "6", "7", "9"]);
  expect(broken("./good.ts", "showTooltip.of({ pos, create: bubble(draw) });")).toEqual([]);
});
