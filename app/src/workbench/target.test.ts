import { describe, expect, test } from "vitest";
import { keyId } from "../features/documents/offlineJournal";
import { documentTarget, parseTarget, type Target, targetKey } from "./target";

describe("targets", () => {
  test("every kind has a key that starts with its kind", () => {
    const key = { root: "vault", path: "a.md" };
    const cases: [Target, string][] = [
      [{ kind: "terminal", id: "s1" }, "terminal:s1"],
      [{ kind: "agent", id: "t1" }, "agent:t1"],
      [documentTarget(key), `document:${keyId(key)}`],
      [{ kind: "run", id: "r1" }, "run:r1"],
      [{ kind: "container", id: "c1" }, "container:c1"],
      [{ kind: "folder", task: "t1" }, "folder:task:t1"],
      [{ kind: "folder", session: "s1" }, "folder:session:s1"],
      [{ kind: "source", projectId: "p1" }, "source:p1"],
      [{ kind: "page", name: "tools" }, "page:tools"],
      [{ kind: "empty", id: "e1" }, "empty:e1"],
    ];
    for (const [target, expected] of cases) {
      expect(targetKey(target)).toBe(expected);
      expect(parseTarget(JSON.parse(JSON.stringify(target)))).toEqual(target);
    }
  });

  test("an unknown kind is kept as saved, and different ones have different keys", () => {
    const raw = { kind: "chat", id: "x" };
    const parsed = parseTarget(raw);
    expect(parsed).toEqual({ kind: "unknown", raw });
    expect(targetKey(parsed!)).toMatch(/^unknown:/);
    expect(targetKey(parsed!)).not.toBe(targetKey(parseTarget({ kind: "chat", id: "y" })!));
  });

  test("extra fields of a known kind are dropped", () => {
    expect(parseTarget({ kind: "run", id: "r1", extra: 1 })).toEqual({ kind: "run", id: "r1" });
  });

  test.each([
    null,
    "terminal:s1",
    [],
    {},
    { kind: 1 },
    { kind: "" },
    { kind: "terminal" },
    { kind: "terminal", id: "" },
    { kind: "terminal", id: "  " },
    { kind: "agent", id: "x".repeat(257) },
    { kind: "run", id: 3 },
    { kind: "container", id: "" },
    { kind: "empty", id: "" },
    { kind: "source", projectId: "" },
    { kind: "folder" },
    { kind: "folder", task: "t", session: "s" },
    { kind: "folder", task: "" },
    { kind: "page", name: "nope" },
    { kind: "document", root: "other", path: "a.md" },
    { kind: "document", root: "vault", path: "a.txt" },
    { kind: "document", root: "vault", path: "../a.md" },
    { kind: "document", root: "vault", path: ".trash/a.md" },
    { kind: "document", root: "project:p", path: "a//b" },
    { kind: "document", root: "project:p", path: ".git/config" },
    { kind: "document", root: "project:p" },
  ])("a wrong shape is refused: %j", (value) => {
    expect(parseTarget(value)).toBeUndefined();
  });

  test("notes and project files are both documents", () => {
    expect(parseTarget({ kind: "document", root: "vault", path: "dir/a.md" })).toBeDefined();
    // The daemon takes the extension in any case.
    expect(parseTarget({ kind: "document", root: "vault", path: "README.MD" })).toBeDefined();
    expect(parseTarget({ kind: "document", root: "project:p", path: "src/a.ts" })).toBeDefined();
    expect(parseTarget({ kind: "terminal", id: "x".repeat(256) })).toBeDefined();
  });
});
