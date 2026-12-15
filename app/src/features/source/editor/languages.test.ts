import { expect, test, vi } from "vitest";
import { detectIndent, detectLanguage } from "./languages";

test("extension and filename win before shebang, including Unicode paths", () => {
  expect(detectLanguage("src/가😀.ts", "#!/bin/bash")).toBe("typescript");
  expect(detectLanguage("Dockerfile", "")).toBe("dockerfile");
  expect(detectLanguage("tools/run script", "#!/usr/bin/env python3\nprint(1)")).toBe("python");
  expect(detectLanguage("script", "#!/usr/bin/env -S bash -eu\necho ok")).toBe("shell");
  expect(detectLanguage("script", "#!/bin/bash")).toBe("shell");
  expect(detectLanguage("unrecognized", "plain text")).toBeUndefined();
});
test("indentation follows a file's tabs or repeated space width", () => {
  expect(detectIndent("a\n\tb\n\t\tc\n")).toBe("\t");
  expect(detectIndent("a\n    b\n        c\n    d")).toBe("    ");
  expect(detectIndent("a\n  b\n    c")).toBe("  ");
  expect(detectIndent("plain")).toBe("  ");
  expect(detectIndent("        x\n         ignored\n         ignored\n  \t\n")).toBe("        ");
  expect(detectIndent(" ".repeat(100_000) + "content\n   x\n")).toBe("   ");
});

test("indentation ignores blank and mixed prefixes and retains the smaller space width on ties", () => {
  expect(detectIndent("  \t한글\r\n\t x\n   \n\t\n    가\n   😀\n\tb")).toBe("   ");
  expect(detectIndent("\t\t내용\n\t\r\n\t가\n   끝")).toBe("\t");
  expect(detectIndent("        \n\t\t\n   ")).toBe("  ");
});

test("indentation samples line 500 and never allocates an array of the other 99,500 lines", () => {
  const text = "plain\n".repeat(499) + "    last sample\r\n  after boundary\n" + "\tignored\n".repeat(99_498) + "\tend";
  const split = vi.spyOn(String.prototype, "split");
  const sample = () => {
    try {
      const indent = detectIndent(text);
      return {
        indent,
        lengths: split.mock.results.map((result) => (result.type === "return" ? result.value.length : 0)),
      };
    } finally {
      split.mockRestore();
    }
  };
  const { indent, lengths } = sample();
  expect(indent).toBe("    ");
  expect(Math.max(0, ...lengths)).toBeLessThanOrEqual(500);
});
