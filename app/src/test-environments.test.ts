import { globSync } from "node:fs";
import { resolve } from "node:path";
import { afterAll, expect, test, vi } from "vitest";
import { testGroups } from "./test-groups";

const fixture = { value: () => 0 };

test("pure module tests start without a document or browser globals", () => {
  expect(typeof window).toBe("undefined");
  expect(typeof document).toBe("undefined");
  vi.spyOn(fixture, "value").mockReturnValue(1);
  expect(fixture.value()).toBe(1);
});

afterAll(() => expect(fixture.value()).toBe(0));

test("the projects still cover every unit file exactly once, with browser tests in jsdom", () => {
  const cwd = resolve(__dirname, "..");
  const all = globSync("src/**/*.test.{ts,tsx}", { cwd });
  const assigned = testGroups.flatMap(({ include, exclude, environment }) => {
    const files = globSync(include, { cwd, exclude });
    expect(files.length).toBeGreaterThan(0);
    if (environment === "node") {
      expect(files).toContain("src/workbench/geometry.test.ts");
      expect(files.some((file) => file.endsWith(".tsx"))).toBe(false);
    } else {
      expect(environment).toBe("jsdom");
      expect(files).toContain("src/features/terminal/keys.test.ts");
    }
    return files;
  });
  expect(assigned.sort()).toEqual(all.sort());
});
